//! The resource server's handle database as the original keeps it, and the alloc, free
//! and control entry rules in front of it.
//!
//! Original path (all executed by the oracle):
//! `_nv000646rm`/`_nv000647rm` -> `_nv054201rm` (rmapiAllocWithSecInfo) -> `_nv056297rm`
//! (serverAllocResource) -> client factory or `_nv056299rm` (serverAllocResourceUnderLock);
//! `_nv000641rm` -> `_nv054234rm` -> `_nv056325rm` (serverFreeResourceTree);
//! `_nv000653rm` -> `_nv014199rm` -> `_nv015942rm` (_rmapiRmControl) -> `_nv056303rm`.
//!
//! Rules and where each one comes from are tabulated in
//! `analysis/closed-driver-580/rmapi-implementation-notes.md`. Storage is fixed-size: when a
//! table is full the request fails with INSUFFICIENT_RESOURCES, where the original would
//! only fail on memory exhaustion.
use crate::resources::{self, ResourceDescriptor};
use crate::rmapi::client::{self, ShareList, SystemView, UserWrites};
use crate::rmapi::control_table::{ControlMethod, ANCESTORS, METHODS};
use crate::rmapi::{escape, status};
use nv_rs_abi::NvStatus;

/// `_nv054244rm` passes this base to `_nv056365rm` (serverSetClientHandleBase).
pub const CLIENT_HANDLE_BASE: u32 = 0xc1d0_0000;
pub const CLIENT_INDEX_MASK: u32 = 0x000f_ffff;
pub const CLIENT_BUCKET_MASK: u32 = 0x3ff;
pub const CLIENT_BUCKET_COUNT: u32 = 0x400;
/// Generated resource handles: RsClient+0xa0 (start) and +0xa4 (count).
pub const RESOURCE_HANDLE_BASE: u32 = 0xcaf0_0000;
pub const RESOURCE_HANDLE_COUNT: u32 = 0x0008_0000;
/// Range a caller may not choose handles from: RsClient+0xa8..=+0xb0, set by the RmClient
/// constructor `_nv054356rm` through `_nv019566rm(client, 0xc9f00000, 0x80000)`.
pub const RESTRICTED_FIRST: u32 = 0xc9f0_0000;
pub const RESTRICTED_LAST: u32 = 0xc9f7_ffff;
/// NVOC class id of RmClientResource, the class of every client's root object.
pub const CLIENT_CLASS_ID: u32 = 0x37a701;
pub const ROOT_CLASS: u32 = escape::ROOT_CLIENT_CLASS;

const CLASS_PRIVILEGED: u32 = 0x200;
const CLASS_KERNEL_PRIVILEGED: u32 = 0x400;
const CLASS_INTERNAL_ONLY: u32 = 0x80;
const ALLOC_FLAG_SERIALIZED: u32 = 1;
const CONTROL_FLAGS_REJECTED: u32 = 3;
const CONTROL_FLAG_SERIALIZED: u32 = 4;
const NONE: u16 = u16::MAX;

/// Who issued the request: the file it came through (the original compares the client's
/// `nv_file_private_t` with the caller's) and whether the caller is an administrator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caller {
    pub owner: u64,
    pub admin: bool,
    /// Bit n: the calling process holds the device node with minor number n open
    /// (`nv_is_gpu_accessible` of the open layer walks the process's descriptors).
    pub gpu_access: u32,
    /// The request is the kernel-built allocation of `NV_ESC_RM_ALLOC_MEMORY` (class 0x71
    /// with a pinned page array), which user callers cannot issue themselves.
    pub pinned: bool,
}

/// One object as class code sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectRef {
    pub client: u32,
    pub handle: u32,
    pub parent: u32,
    pub class: u32,
    pub internal_class: u32,
}

/// What a constructor may ask about the request beyond its own object.
pub struct Scope<'a> {
    pub caller: &'a Caller,
    /// The file that owns a client handle; `None` when no such client exists.
    pub owner_of: &'a dyn Fn(u32) -> Option<u64>,
    /// An allocation the constructor makes itself through the internal RM API, as the
    /// original's constructors do (a channel group's graphics context objects, a
    /// channel's physical channel): a child of `parent` (an object of the same client) of
    /// class `class`, with a generated handle, which is returned. The resource exists once
    /// the constructor has succeeded; a failing constructor leaves only the handle
    /// counter advanced. `None` when no handle or no room is left.
    pub internal: &'a dyn Fn(u32, u32) -> Option<u32>,
}

/// Internal allocations one constructor can make.
pub const INTERNAL_PER_REQUEST: usize = 4;

/// Class-specific behaviour behind the resource server. A constructor runs after every
/// server check has passed and the handle has been assigned.
pub trait Objects {
    fn construct(
        &mut self,
        object: &ObjectRef,
        descriptor: &'static ResourceDescriptor,
        params: &mut [u8],
        scope: &Scope,
    ) -> NvStatus;
    fn destruct(&mut self, object: &ObjectRef);
    fn control(
        &mut self,
        object: &ObjectRef,
        method: &ControlMethod,
        params: &mut [u8],
    ) -> NvStatus;
    /// A resource of the same client that has made itself a dependant of `object`
    /// (`refAddDependant`). Before `object` is destroyed each one is invalidated: its
    /// destructor runs, its handle stays assigned and answers RESOURCE_LOST until it is
    /// freed. Asked again after each invalidation, until `None`.
    fn dependant(&mut self, _object: &ObjectRef) -> Option<u32> {
        None
    }
    /// A command of the client object that reads other objects of the client (0xd01).
    fn client_control(&mut self, _client: u32, _cmd: u32, _params: &mut [u8]) -> NvStatus {
        status::NOT_SUPPORTED
    }
}

/// No class other than the client is available: constructors and controls answer
/// NOT_SUPPORTED. This is the production table of the first slice.
pub struct NoObjects;
impl Objects for NoObjects {
    fn construct(
        &mut self,
        _: &ObjectRef,
        _: &'static ResourceDescriptor,
        _: &mut [u8],
        _: &Scope,
    ) -> NvStatus {
        status::NOT_SUPPORTED
    }
    fn destruct(&mut self, _: &ObjectRef) {}
    fn control(&mut self, _: &ObjectRef, _: &ControlMethod, _: &mut [u8]) -> NvStatus {
        status::NOT_SUPPORTED
    }
}

/// NVOS21/NVOS64 fields the server reads and writes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alloc {
    pub root: u32,
    pub parent: u32,
    pub new: u32,
    pub class: u32,
    pub flags: u32,
}

/// NVOS54 fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    pub client: u32,
    pub object: u32,
    pub cmd: u32,
    pub flags: u32,
    pub params_size: u32,
    pub pointer_nonnull: bool,
}

/// What the adapter does before it calls [`Server::control`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlPlan {
    /// Finished without touching the parameter block.
    Done(NvStatus),
    /// Copy this many bytes of the parameter block in, call `control`, copy them back.
    Copy(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Freed {
    pub status: NvStatus,
    /// The request freed a client itself: the caller purges that client's OS events
    /// (`_nv054153rm`).
    pub client: bool,
}

#[derive(Clone, Copy)]
struct Client {
    handle: u32,
    owner: u64,
    /// RsClient+0xb8: next generated resource index.
    generator: u32,
    share: ShareList,
}

#[derive(Clone, Copy)]
struct Resource {
    client: u32,
    handle: u32,
    parent: u32,
    class: u32,
    internal_class: u32,
    high_priority: bool,
    /// Destroyed as a dependant of another resource; the handle is still assigned.
    invalidated: bool,
}

pub struct Server<const C: usize, const R: usize> {
    clients: [Option<Client>; C],
    resources: [Option<Resource>; R],
    /// RsServer `clientCurrentHandleIndex`.
    client_index: u32,
    /// Pending-free list of the request being served (slot numbers).
    order: [u16; R],
}

impl<const C: usize, const R: usize> Default for Server<C, R> {
    fn default() -> Self {
        Self::new()
    }
}

/// A command with a zero command or interface field is a NULL command: it succeeds before
/// any other check.
pub const fn is_null_command(cmd: u32) -> bool {
    cmd & 0x3fff == 0
}

/// `_nv054283rm` (rmapiutilGetControlInfo): the class is named by the command's upper half
/// and only that class's own export table is searched.
pub fn control_info(cmd: u32) -> Option<&'static ControlMethod> {
    let class = resources::lookup(cmd >> 16)?.internal_class;
    find_method(class, cmd)
}

fn find_method(class: u32, cmd: u32) -> Option<&'static ControlMethod> {
    METHODS
        .binary_search_by(|method| (method.class, method.id).cmp(&(class, cmd)))
        .ok()
        .map(|index| &METHODS[index])
}

/// The object's class first, then its ancestors, as `resControlLookup` walks them.
fn object_method(class: u32, cmd: u32) -> Option<&'static ControlMethod> {
    if let Some(method) = find_method(class, cmd) {
        return Some(method);
    }
    let ancestors = ANCESTORS
        .binary_search_by(|entry| entry.0.cmp(&class))
        .ok()
        .map(|index| ANCESTORS[index].1)?;
    ancestors
        .iter()
        .find_map(|ancestor| find_method(*ancestor, cmd))
}

impl<const C: usize, const R: usize> Server<C, R> {
    pub const fn new() -> Self {
        Self {
            clients: [None; C],
            resources: [None; R],
            client_index: 0,
            order: [NONE; R],
        }
    }
    pub fn client_count(&self) -> usize {
        self.clients.iter().flatten().count()
    }
    pub fn resource_count(&self) -> usize {
        self.resources.iter().flatten().count()
    }
    pub fn client_exists(&self, handle: u32) -> bool {
        self.client_slot(handle).is_some()
    }
    /// The file a client was allocated through.
    pub fn client_owner(&self, handle: u32) -> Option<u64> {
        let slot = self.client_slot(handle)?;
        self.clients[slot].map(|client| client.owner)
    }
    /// Parent and class of a live object; the client's root object has parent 0.
    pub fn object(&self, client: u32, handle: u32) -> Option<ObjectRef> {
        self.client_slot(client)?;
        if handle == client {
            return Some(ObjectRef {
                client,
                handle,
                parent: 0,
                class: ROOT_CLASS,
                internal_class: CLIENT_CLASS_ID,
            });
        }
        self.resource_slot(client, handle)
            .and_then(|slot| self.resources[slot])
            .map(|resource| resource.object())
    }
    /// The share policies recorded for a client by 0xd04.
    pub fn share_list(&self, client: u32) -> Option<&ShareList> {
        let slot = self.client_slot(client)?;
        self.clients[slot].as_ref().map(|entry| &entry.share)
    }

    fn client_slot(&self, handle: u32) -> Option<usize> {
        self.clients
            .iter()
            .position(|entry| entry.is_some_and(|client| client.handle == handle))
    }
    fn resource_slot(&self, client: u32, handle: u32) -> Option<usize> {
        self.resources.iter().position(|entry| {
            entry.is_some_and(|resource| resource.client == client && resource.handle == handle)
        })
    }
    fn invalidated(&self, client: u32, handle: u32) -> bool {
        self.resource_slot(client, handle)
            .and_then(|slot| self.resources[slot])
            .is_some_and(|resource| resource.invalidated)
    }
    fn object_exists(&self, client: u32, handle: u32) -> bool {
        handle == client || self.resource_slot(client, handle).is_some()
    }

    /// `_serverCreateEntryAndLockForNewClient` with a zero handle: the index advances once
    /// per attempt; inside a bucket an occupied handle moves on by the bucket count; leaving
    /// the handle prefix means trying the next index.
    fn generate_client_handle(&mut self) -> Result<u32, NvStatus> {
        let mut index = self.client_index;
        let first_bucket = index & CLIENT_BUCKET_MASK;
        loop {
            let start = CLIENT_HANDLE_BASE | index;
            index = if index >= CLIENT_INDEX_MASK {
                0
            } else {
                index + 1
            };
            if index & CLIENT_BUCKET_MASK == first_bucket {
                return Err(status::INSUFFICIENT_RESOURCES);
            }
            let mut handle = start;
            let mut steps = 0;
            while self.client_exists(handle) && steps <= C {
                handle = handle.wrapping_add(CLIENT_BUCKET_COUNT);
                steps += 1;
            }
            if handle & !CLIENT_INDEX_MASK == start & !CLIENT_INDEX_MASK {
                self.client_index = index;
                return Ok(handle);
            }
        }
    }

    fn alloc_client(
        &mut self,
        caller: &Caller,
        request: &mut Alloc,
        params: &mut [u8],
    ) -> NvStatus {
        let Some(slot) = self.clients.iter().position(Option::is_none) else {
            return status::INSUFFICIENT_RESOURCES;
        };
        let handle = if request.root == 0 {
            match self.generate_client_handle() {
                Ok(handle) => handle,
                Err(status) => return status,
            }
        } else {
            if self.client_exists(request.root) {
                return status::INSERT_DUPLICATE_NAME;
            }
            request.root
        };
        // serverAllocClient stores the handle as hResource before the client object exists;
        // it stays in the reply when construction then fails.
        request.new = handle;
        if request.parent != 0 {
            return status::OBJECT_NOT_FOUND;
        }
        self.clients[slot] = Some(Client {
            handle,
            owner: caller.owner,
            generator: 0,
            share: ShareList::new(),
        });
        if params.len() >= 4 {
            params[..4].copy_from_slice(&handle.to_le_bytes());
        }
        status::OK
    }

    /// `_nv019538rm` (clientGenResourceHandle).
    fn generate_resource_handle(&mut self, slot: usize) -> Result<u32, NvStatus> {
        let client = self.clients[slot].expect("client slot is live");
        let mut generator = client.generator;
        let mut first = None;
        let result = loop {
            let handle = RESOURCE_HANDLE_BASE + generator % RESOURCE_HANDLE_COUNT;
            generator = generator.wrapping_add(1);
            if !self.object_exists(client.handle, handle) {
                break Ok(handle);
            }
            match first {
                None => first = Some(handle),
                Some(start) if start == handle => break Err(status::INSUFFICIENT_RESOURCES),
                Some(_) => {}
            }
        };
        if let Some(entry) = self.clients[slot].as_mut() {
            entry.generator = generator;
        }
        result
    }

    /// `NV_ESC_RM_ALLOC` after the dispatcher. `pointer_nonnull` says whether the caller
    /// passed a parameter pointer; `params` is the copied-in block, whose length is
    /// `resources::parameter_size(class, pointer_nonnull)` (empty when that fails: the
    /// failure is reported from here). The size field of NVOS64 is not consulted, as in the
    /// original.
    pub fn alloc<O: Objects>(
        &mut self,
        caller: &Caller,
        request: &mut Alloc,
        pointer_nonnull: bool,
        params: &mut [u8],
        objects: &mut O,
    ) -> NvStatus {
        // serverAllocApiCopyIn (_nv056291rm): class and parameter rules come first.
        let expected = match resources::parameter_size(request.class, pointer_nonnull) {
            Ok(size) => size as usize,
            Err(status) => return status,
        };
        if params.len() != expected {
            return status::INVALID_ARGUMENT;
        }
        if request.flags & ALLOC_FLAG_SERIALIZED != 0 {
            return status::LIB_RM_VERSION_MISMATCH;
        }
        if escape::is_client_class(request.class) {
            return self.alloc_client(caller, request, params);
        }
        let Some(descriptor) = resources::lookup(request.class) else {
            return status::INVALID_CLASS;
        };
        let Some(client_slot) = self.client_slot(request.root) else {
            return status::INVALID_OBJECT_HANDLE;
        };
        let client = self.clients[client_slot].expect("client slot is live");
        if client.owner != caller.owner {
            return status::INVALID_CLIENT;
        }
        // _nv056299rm from here on.
        if descriptor.flags & CLASS_KERNEL_PRIVILEGED != 0
            || (descriptor.flags & CLASS_PRIVILEGED != 0 && !caller.admin)
        {
            return status::INSUFFICIENT_PERMISSIONS;
        }
        let parent = if request.new == request.root {
            if !descriptor.parents.is_empty() {
                return status::INVALID_OBJECT_PARENT;
            }
            None
        } else {
            match self.object(request.root, request.parent) {
                Some(parent) => Some(parent),
                None => return status::OBJECT_NOT_FOUND,
            }
        };
        if descriptor.flags & CLASS_INTERNAL_ONLY != 0 {
            return status::INVALID_CLASS;
        }
        if let Some(parent) = parent {
            if !descriptor.multi_instance
                && self.resources.iter().flatten().any(|resource| {
                    resource.client == request.root
                        && resource.parent == parent.handle
                        && resource.internal_class == descriptor.internal_class
                })
            {
                return status::STATE_IN_USE;
            }
            if !descriptor.any_parent && !descriptor.parents.contains(&parent.internal_class) {
                return status::INVALID_OBJECT_PARENT;
            }
        }
        // clientAssignResourceHandle (_nv019503rm).
        let handle = if request.new == 0 {
            match self.generate_resource_handle(client_slot) {
                Ok(handle) => handle,
                Err(status) => return status,
            }
        } else {
            if request.new == request.root
                || (RESTRICTED_FIRST..=RESTRICTED_LAST).contains(&request.new)
            {
                return status::INVALID_OBJECT_HANDLE;
            }
            if self.object_exists(request.root, request.new) {
                return status::INSERT_DUPLICATE_NAME;
            }
            request.new
        };
        request.new = handle;
        let Some(slot) = self.resources.iter().position(Option::is_none) else {
            return status::INSUFFICIENT_RESOURCES;
        };
        let resource = Resource {
            client: request.root,
            handle,
            parent: parent.map_or(request.root, |parent| parent.handle),
            class: request.class,
            internal_class: descriptor.internal_class,
            high_priority: descriptor.free_priority != 0,
            invalidated: false,
        };
        let clients = &self.clients;
        let owner_of = |handle: u32| {
            clients
                .iter()
                .flatten()
                .find(|client| client.handle == handle)
                .map(|client| client.owner)
        };
        // Internal allocations of the constructor: handles come from the client's
        // generator (`_nv019538rm`), in the order the constructor asks.
        let generator = core::cell::Cell::new(
            self.clients[client_slot].map_or(client.generator, |entry| entry.generator),
        );
        let pending = core::cell::Cell::new([(0u32, 0u32, 0u32); INTERNAL_PER_REQUEST]);
        let count = core::cell::Cell::new(0usize);
        let resources = &self.resources;
        let free_slots = resources.iter().filter(|entry| entry.is_none()).count();
        let internal = |parent: u32, class: u32| {
            if count.get() >= INTERNAL_PER_REQUEST || count.get() + 1 >= free_slots {
                return None;
            }
            let mut tries = 0;
            let found = loop {
                let candidate = RESOURCE_HANDLE_BASE + generator.get() % RESOURCE_HANDLE_COUNT;
                generator.set(generator.get().wrapping_add(1));
                let used = candidate == handle
                    || resources.iter().flatten().any(|resource| {
                        resource.client == request.root && resource.handle == candidate
                    });
                if !used {
                    break candidate;
                }
                tries += 1;
                if tries > R {
                    return None;
                }
            };
            let mut list = pending.get();
            list[count.get()] = (found, parent, class);
            pending.set(list);
            count.set(count.get() + 1);
            Some(found)
        };
        let scope = Scope {
            caller,
            owner_of: &owner_of,
            internal: &internal,
        };
        let constructed = objects.construct(&resource.object(), descriptor, params, &scope);
        let (generator, pending, count) = (generator.get(), pending.get(), count.get());
        if let Some(entry) = self.clients[client_slot].as_mut() {
            entry.generator = generator;
        }
        if constructed != status::OK {
            return constructed;
        }
        self.resources[slot] = Some(resource);
        for (handle, parent, class) in pending.iter().take(count) {
            let Some(descriptor) = resources::lookup(*class) else {
                continue;
            };
            if let Some(free) = self.resources.iter().position(Option::is_none) {
                self.resources[free] = Some(Resource {
                    client: request.root,
                    handle: *handle,
                    parent: *parent,
                    class: *class,
                    internal_class: descriptor.internal_class,
                    high_priority: descriptor.free_priority != 0,
                    invalidated: false,
                });
            }
        }
        status::OK
    }

    fn list_len(&self) -> usize {
        self.order
            .iter()
            .position(|slot| *slot == NONE)
            .unwrap_or(R)
    }
    /// listRemove + listPrependExisting on the pending-free list.
    fn move_to_front(&mut self, slot: u16) {
        let len = self.list_len();
        let position = self.order[..len].iter().position(|entry| *entry == slot);
        let end = position.unwrap_or(len.min(R - 1));
        // black_box: a plain shift loop is lowered to memmove, which the kernel build of
        // this crate cannot link.
        let mut index = end;
        while index > 0 {
            self.order[index] = core::hint::black_box(self.order[index - 1]);
            index -= 1;
        }
        self.order[0] = slot;
    }
    /// The next child of `parent` after `after` in the child map's order: NVOC class id,
    /// then handle.
    fn next_child(&self, client: u32, parent: u32, after: Option<(u32, u32)>) -> Option<usize> {
        let mut best: Option<(usize, (u32, u32))> = None;
        for (slot, entry) in self.resources.iter().enumerate() {
            let Some(resource) = entry else { continue };
            if resource.client != client || resource.parent != parent {
                continue;
            }
            let key = (resource.internal_class, resource.handle);
            if after.is_some_and(|after| key <= after) {
                continue;
            }
            if best.is_none_or(|(_, best_key)| key < best_key) {
                best = Some((slot, key));
            }
        }
        best.map(|(slot, _)| slot)
    }
    /// clientUpdatePendingFreeList(target, move = true): the target goes to the front, then
    /// each child subtree in child-map order, so the list ends up in reverse pre-order.
    fn update_pending(&mut self, root_slot: usize) {
        let root = self.resources[root_slot].expect("slot is live");
        let mut current = root;
        let mut current_slot = root_slot;
        loop {
            self.move_to_front(current_slot as u16);
            // Pre-order successor: first child, else the next sibling of the nearest
            // ancestor (inside the subtree) that has one.
            if let Some(child) = self.next_child(current.client, current.handle, None) {
                current_slot = child;
                current = self.resources[child].expect("slot is live");
                continue;
            }
            loop {
                if current.handle == root.handle {
                    return;
                }
                let key = (current.internal_class, current.handle);
                if let Some(sibling) = self.next_child(current.client, current.parent, Some(key)) {
                    current_slot = sibling;
                    current = self.resources[sibling].expect("slot is live");
                    break;
                }
                let Some(parent_slot) = self.resource_slot(current.client, current.parent) else {
                    return;
                };
                current = self.resources[parent_slot].expect("slot is live");
            }
        }
    }
    /// Builds the pending-free list for `target` (a resource slot) or, with `None`, for
    /// every resource of `client`: serverFreeResourceTree's clientUpdatePendingFreeList and
    /// the RmClient post-processing `rmclientPostProcessPendingFreeList`, which moves each
    /// high-priority resource (class record `freePriority` 1) and its subtree to the front.
    fn build_free_order(&mut self, client: u32, target: Option<usize>) {
        for entry in self.order.iter_mut() {
            *entry = core::hint::black_box(NONE);
        }
        match target {
            Some(slot) => self.update_pending(slot),
            None => {
                let mut after = None;
                while let Some(child) = self.next_child(client, client, after) {
                    let resource = self.resources[child].expect("slot is live");
                    after = Some((resource.internal_class, resource.handle));
                    self.update_pending(child);
                }
            }
        }
        // The walk visits the list as it stood before each move; a moved entry lands in
        // front of the walk, so visiting by handle of the remembered successor is exact.
        let mut position = 0;
        while position < self.list_len() {
            let slot = self.order[position];
            let next = if position + 1 < self.list_len() {
                self.order[position + 1]
            } else {
                NONE
            };
            if target.is_some_and(|target| target == slot as usize) {
                break;
            }
            if self.resources[slot as usize].is_some_and(|resource| resource.high_priority) {
                self.update_pending(slot as usize);
            }
            if next == NONE {
                break;
            }
            position = self.order[..self.list_len()]
                .iter()
                .position(|entry| *entry == next)
                .unwrap_or(R);
        }
    }

    /// `NV_ESC_RM_FREE`. The `hObjectParent` field of NVOS00 is not passed on by the
    /// original thunk `_nv000641rm` and is not looked at here.
    pub fn free<O: Objects>(
        &mut self,
        caller: &Caller,
        root: u32,
        object: u32,
        objects: &mut O,
    ) -> Freed {
        let fail = |status| Freed {
            status,
            client: false,
        };
        let Some(client_slot) = self.client_slot(root) else {
            return fail(status::INVALID_OBJECT_HANDLE);
        };
        if self.clients[client_slot].is_some_and(|client| client.owner != caller.owner) {
            return fail(status::INVALID_CLIENT);
        }
        if object == root {
            self.free_client(client_slot, objects);
            return Freed {
                status: status::OK,
                client: true,
            };
        }
        let Some(slot) = self.resource_slot(root, object) else {
            // Compatibility mode of serverFreeResourceTreeLockAndFindResource.
            return fail(status::OK);
        };
        self.build_free_order(root, Some(slot));
        self.destroy_listed(objects);
        fail(status::OK)
    }

    fn destroy_listed<O: Objects>(&mut self, objects: &mut O) {
        for position in 0..R {
            let slot = self.order[position];
            if slot == NONE {
                break;
            }
            if let Some(resource) = self.resources[slot as usize].take() {
                // The dependants go first (observed order of `_nv019537rm` calls). One that
                // is itself on this request's pending-free list is freed here for good; any
                // other is invalidated and keeps its handle until it is freed. The same
                // happens to the dependant's own subtree, children first: the recursive
                // serverFreeResourceTree of the dependant carries its invalidate-only flag
                // to every resource below it (public `rs_server.c`).
                while let Some(handle) = objects.dependant(&resource.object()) {
                    let Some(dependant_slot) = self.resource_slot(resource.client, handle) else {
                        break;
                    };
                    if self.resources[dependant_slot].is_none_or(|dependant| dependant.invalidated)
                    {
                        break;
                    }
                    self.retire_subtree(dependant_slot, position, objects);
                }
                objects.destruct(&resource.object());
            }
        }
    }

    /// The last child of `parent` in child-map order that has not been invalidated.
    fn last_live_child(&self, client: u32, parent: u32) -> Option<usize> {
        let mut best: Option<(usize, (u32, u32))> = None;
        for (slot, entry) in self.resources.iter().enumerate() {
            let Some(resource) = entry else { continue };
            if resource.client != client || resource.parent != parent || resource.invalidated {
                continue;
            }
            let key = (resource.internal_class, resource.handle);
            if best.is_none_or(|(_, best_key)| key > best_key) {
                best = Some((slot, key));
            }
        }
        best.map(|(slot, _)| slot)
    }

    /// Destroys the subtree of a dependant in the order of its own pending-free list
    /// (reverse pre-order: the last child's subtree first, the root last). A resource
    /// that is on the current request's list after `position` is freed for good; any
    /// other is invalidated and keeps its handle.
    fn retire_subtree<O: Objects>(&mut self, root_slot: usize, position: usize, objects: &mut O) {
        loop {
            let mut current = root_slot;
            while let Some(child) = self.resources[current]
                .and_then(|resource| self.last_live_child(resource.client, resource.handle))
            {
                current = child;
            }
            let pending = self.order[position + 1..]
                .iter()
                .take_while(|slot| **slot != NONE)
                .any(|slot| *slot as usize == current);
            let Some(entry) = self.resources[current].as_mut() else {
                return;
            };
            entry.invalidated = true;
            let object = entry.object();
            if pending {
                self.resources[current] = None;
            }
            objects.destruct(&object);
            if current == root_slot {
                return;
            }
        }
    }

    fn free_client<O: Objects>(&mut self, client_slot: usize, objects: &mut O) {
        let client = self.clients[client_slot].expect("client slot is live");
        self.build_free_order(client.handle, None);
        self.destroy_listed(objects);
        objects.destruct(&ObjectRef {
            client: client.handle,
            handle: client.handle,
            parent: 0,
            class: ROOT_CLASS,
            internal_class: CLIENT_CLASS_ID,
        });
        self.clients[client_slot] = None;
    }

    /// Frees `handle` of `client` and its subtree whoever asks: the adapter of the GPU the
    /// object is bound to is being shut down (public `RmShutdownAdapter`, which deletes the
    /// devices of every client on that GPU before it detaches it).
    pub fn free_object<O: Objects>(&mut self, client: u32, handle: u32, objects: &mut O) -> bool {
        let Some(slot) = self.resource_slot(client, handle) else {
            return false;
        };
        self.build_free_order(client, Some(slot));
        self.destroy_listed(objects);
        true
    }

    /// Frees every client that was allocated through `owner` (`rm_cleanup_file_private`).
    /// Returns how many clients were freed.
    pub fn close_owner<O: Objects>(&mut self, owner: u64, objects: &mut O) -> usize {
        let mut freed = 0;
        for slot in 0..C {
            if self.clients[slot].is_some_and(|client| client.owner == owner) {
                self.free_client(slot, objects);
                freed += 1;
            }
        }
        freed
    }

    /// The checks of `_rmapiRmControl` that precede the parameter copy.
    pub fn control_plan(&self, caller: &Caller, request: &Control) -> ControlPlan {
        if is_null_command(request.cmd) {
            return ControlPlan::Done(status::OK);
        }
        if request.flags & CONTROL_FLAGS_REJECTED != 0 {
            return ControlPlan::Done(status::INVALID_ARGUMENT);
        }
        if request.cmd == client::CMD_BUILD_VERSION {
            // Deprecated command: _nv014199rm hands it to a converter that copies its own
            // 40-byte structure whatever size the caller declared.
            if request.flags & CONTROL_FLAG_SERIALIZED != 0 {
                return ControlPlan::Done(status::NOT_SUPPORTED);
            }
            if !request.pointer_nonnull {
                return ControlPlan::Done(status::INVALID_ARGUMENT);
            }
            return ControlPlan::Copy(40);
        }
        let Some(slot) = self.client_slot(request.client) else {
            return ControlPlan::Done(status::INVALID_CLIENT);
        };
        if self.clients[slot].is_some_and(|client| client.owner != caller.owner) {
            return ControlPlan::Done(status::INVALID_CLIENT);
        }
        if control_info(request.cmd).is_some_and(|method| method.param_size != request.params_size)
            || (request.params_size != 0) != request.pointer_nonnull
        {
            return ControlPlan::Done(status::INVALID_ARGUMENT);
        }
        ControlPlan::Copy(request.params_size as usize)
    }

    /// `NV_ESC_RM_CONTROL`. `params` holds the bytes [`Self::control_plan`] asked for.
    /// `writes` receives the string copies of 0x101, to be performed by the adapter.
    pub fn control<O: Objects, S: SystemView>(
        &mut self,
        caller: &Caller,
        request: &Control,
        params: &mut [u8],
        system: &S,
        objects: &mut O,
        writes: &mut UserWrites,
    ) -> NvStatus {
        writes.count = 0;
        let expected = match self.control_plan(caller, request) {
            ControlPlan::Done(status) => return status,
            ControlPlan::Copy(size) => size,
        };
        if params.len() != expected {
            return status::INVALID_ARGUMENT;
        }
        if request.cmd == client::CMD_BUILD_VERSION {
            // The converter runs 0x13e on (hClient, hClient) with kernel credentials: the
            // client has to exist, the object handle and the calling file are not checked.
            if !self.client_exists(request.client) {
                return status::INVALID_CLIENT;
            }
            return client::build_version(params, writes);
        }
        let Some(object) = self.object(request.client, request.object) else {
            return status::OBJECT_NOT_FOUND;
        };
        if self.invalidated(request.client, request.object) {
            return status::RESOURCE_LOST;
        }
        let Some(method) = object_method(object.internal_class, request.cmd) else {
            return status::NOT_SUPPORTED;
        };
        if request.flags & CONTROL_FLAG_SERIALIZED != 0 {
            return status::LIB_RM_VERSION_MISMATCH;
        }
        if object.internal_class != CLIENT_CLASS_ID {
            return objects.control(&object, method, params);
        }
        match request.cmd {
            client::CMD_BUILD_VERSION_V2 => client::build_version_v2(params),
            client::CMD_FEATURES => client::features(system, params),
            client::CMD_ATTACHED_IDS => client::attached_ids(system, params),
            client::CMD_ID_INFO => client::id_info(system, params),
            client::CMD_ID_INFO_V2 => client::id_info_v2(system, params),
            client::CMD_PROBED_IDS => client::probed_ids(system, params),
            client::CMD_ATTACH_IDS => client::attach_ids(system, params),
            client::CMD_ACTIVE_DEVICE_IDS => client::active_device_ids(system, params),
            client::CMD_BOOST_GROUP_INFO => client::boost_group_info(params),
            client::CMD_MEMOP_ENABLE => client::memop_enable(system, params),
            client::CMD_FABRIC_STATUS => client::fabric_status(system, params),
            client::CMD_DETACH_IDS => client::detach_ids(system, params),
            client::CMD_SET_INHERITED_SHARE_POLICY => {
                let slot = self
                    .client_slot(request.client)
                    .expect("checked by the plan");
                let mut share = self.clients[slot].expect("client slot is live").share;
                let result = share
                    .set_inherited(request.client, params, |handle| self.client_exists(handle));
                if let Some(entry) = self.clients[slot].as_mut() {
                    entry.share = share;
                }
                result
            }
            // The other RmClientResource commands have no body yet, unless the class
            // table answers them from its objects.
            _ => objects.client_control(request.client, request.cmd, params),
        }
    }
}

impl Resource {
    fn object(&self) -> ObjectRef {
        ObjectRef {
            client: self.client,
            handle: self.handle,
            parent: self.parent,
            class: self.class,
            internal_class: self.internal_class,
        }
    }
}
