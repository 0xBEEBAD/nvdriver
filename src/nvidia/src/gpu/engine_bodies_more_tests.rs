extern crate std;
use super::*;
use crate::gpu::{
    bus_stage,
    engine_bodies::{self, Arguments, States},
    engine_construct::{self, child, child_present, Constructed},
    engine_live_support::{image, load, poke, Block, Call, Event, Image, Live},
    engine_set::{
        tests::{run_passes, Journal, World},
        Binding, EngineSet,
    },
    intr_init, kernel_mc, mc_init, mc_load,
    registers::RegisterIo,
    timer::{
        self,
        init::{Diagnostic, Selection, SystemTime},
    },
};
use std::{
    cell::Cell,
    collections::BTreeMap,
    format,
    rc::Rc,
    string::{String, ToString},
    vec::Vec,
};

type Service<T> = Result<T, NvStatus>;

fn executed(status: u64) -> Service<ExecutedStatus> {
    Ok(ExecutedStatus::completed(NvStatus(status as u32)))
}

/// The platform of the bodies, answering every register access and callee
/// with what the original run recorded for the same callback, in order. A
/// request the original did not make at that point fails the test.
struct Replay {
    blocks: Vec<Block>,
    block: usize,
    cursor: usize,
    /// GPU child offset -> object present, from `engine_construct`.
    children: BTreeMap<u16, bool>,
    gpu: engine_construct::GpuFields,
    intr_3f7: bool,
    selection_24e: bool,
    mc_load_inputs: Service<mc_load::Inputs>,
    /// The pointer at 11d8 of the GPU+22c8 object (Lpwr) is set.
    lpwr_11d8: bool,
    observed: BTreeMap<u32, bool>,
    default_present: BTreeMap<u32, bool>,
    reads: usize,
    writes: usize,
    calls: usize,
}

impl Replay {
    fn place(&self) -> String {
        let block = &self.blocks[self.block];
        format!(
            "{:x} {} event {}",
            block.descriptor,
            block.slot.name(),
            self.cursor
        )
    }
    fn next(&mut self) -> Event {
        let event = self.blocks[self.block]
            .events
            .get(self.cursor)
            .cloned()
            .unwrap_or_else(|| panic!("{}: the original made no further request", self.place()));
        self.cursor += 1;
        event
    }
    fn call(&mut self, name: &str) -> Call {
        match self.next() {
            Event::Call(call) if call.name == name => {
                self.calls += 1;
                call
            }
            other => panic!(
                "{}: expected {name}, the original has {other:?}",
                self.place()
            ),
        }
    }
    /// A callee reached through an object's function table: any name.
    fn any_call(&mut self) -> Call {
        match self.next() {
            Event::Call(call) => {
                self.calls += 1;
                call
            }
            other => panic!(
                "{}: expected a call, the original has {other:?}",
                self.place()
            ),
        }
    }
    /// `_nv049786rm(GPU, key)`: the fixture of the oracle has no key.
    fn registry(&mut self, key: &str) -> Service<Result<u32, NvStatus>> {
        match self.next() {
            Event::Registry { key: found, status } if found == key => {
                assert_ne!(
                    status, 0,
                    "{key}: a present key needs its value in the oracle"
                );
                self.calls += 1;
                Ok(Err(NvStatus(status)))
            }
            other => panic!(
                "{}: expected registry {key}, the original has {other:?}",
                self.place()
            ),
        }
    }
    fn child(&self, offset: u16) -> Service<bool> {
        Ok(self.children[&offset])
    }
    fn unexpected<T>(&self, what: &str) -> Service<T> {
        panic!("{}: {what} is not on the original's path", self.place())
    }
}

impl RegisterIo for Replay {
    fn read32(&mut self, offset: u32) -> Service<u32> {
        match self.next() {
            Event::Read {
                offset: found,
                value,
            } if found == offset => {
                self.reads += 1;
                Ok(value)
            }
            other => panic!(
                "{}: read of {offset:x}, the original has {other:?}",
                self.place()
            ),
        }
    }
    fn write32(&mut self, offset: u32, value: u32) -> Service<()> {
        match self.next() {
            Event::Write {
                offset: found,
                value: expected,
            } if found == offset && expected == value => {
                self.writes += 1;
                Ok(())
            }
            other => panic!(
                "{}: write {offset:x} = {value:x}, the original has {other:?}",
                self.place()
            ),
        }
    }
}

impl Arguments for Replay {
    fn gpu_90f(&mut self) -> Service<u8> {
        Ok(self.gpu.gpu_90f)
    }
    fn gpu_e00(&mut self) -> Service<bool> {
        Ok(self.gpu.gpu_e00)
    }
    fn mc_load_inputs(&mut self) -> Service<mc_load::Inputs> {
        self.mc_load_inputs
    }
    fn intr_3f7(&mut self) -> Service<bool> {
        Ok(self.intr_3f7)
    }
    fn gmmu_present(&mut self) -> Service<bool> {
        self.child(child::GPU_1F90)
    }
    fn timer_selection(&mut self) -> Service<Selection> {
        Ok(Selection {
            gpu_90b: self.gpu.gpu_90b,
            timer_24e: self.selection_24e,
            gpu_998: self.gpu.gpu_998,
            gpu_69e4: self.gpu.gpu_69e4,
            gpu_e01: self.gpu.gpu_e01,
        })
    }
}

impl mc_init::Diagnostics for Replay {
    fn log(&mut self, _module: u32, _location: u32) -> Service<()> {
        self.unexpected("an OBJMC log")
    }
    fn assert_failed(&mut self, _line: u32) -> Service<()> {
        self.unexpected("an OBJMC assertion")
    }
}
impl mc_init::PreInitServices for Replay {
    fn nv031034(&mut self, index: u32, key: u32) -> Service<ExecutedStatus> {
        let call = self.call("_nv031034rm");
        assert_eq!((call.arg(1), call.arg(2)), (index.into(), key.into()));
        executed(call.value())
    }
    fn disable_gr_auto(&mut self) -> Service<Result<u32, NvStatus>> {
        self.registry("DisableGrAuto")
    }
    fn nv031133(&mut self, _index: u32, _key: u32, _value: u32) -> Service<ExecutedStatus> {
        executed(self.call("_nv031133rm").value())
    }
}
impl mc_init::InitLockedServices for Replay {
    fn nv054113(&mut self) -> Service<bool> {
        Ok(self.call("_nv054113rm").value() & 0xff != 0)
    }
    fn gpu_1ec0_present(&mut self) -> Service<bool> {
        self.child(child::GPU_1EC0)
    }
    fn nv044918(&mut self) -> Service<ExecutedStatus> {
        let call = self.call("_nv044918rm");
        assert_eq!(call.args[1], "MemorySystem");
        executed(call.value())
    }
    fn gpu_20e8_present(&mut self) -> Service<bool> {
        self.child(child::GPU_20E8)
    }
    fn gpu_20e8_slot_1b0(&mut self) -> Service<ExecutedStatus> {
        // The GV100 function at slot 1b0 of the I2c object.
        let call = self.call("_nv036695rm");
        assert_eq!(call.args[1], "I2c");
        executed(call.value())
    }
    fn gpu_2120_present(&mut self) -> Service<bool> {
        self.child(child::GPU_2120)
    }
}
impl mc_init::InitUnlockedServices for Replay {
    fn nv054113(&mut self) -> Service<bool> {
        Ok(self.call("_nv054113rm").value() & 0xff != 0)
    }
    fn enable_core_voltage(&mut self) -> Service<Result<u32, NvStatus>> {
        self.registry("EnableCoreVoltage")
    }
    fn override_idle_slowdown_settings(&mut self) -> Service<Result<u32, NvStatus>> {
        self.registry("RmOverrideIdleSlowdownSettings")
    }
    fn enable_pre_exception(&mut self) -> Service<Result<u32, NvStatus>> {
        self.registry("RmEnablePreException")
    }
    fn skip_rc_on_exceptions(&mut self) -> Service<Result<u32, NvStatus>> {
        self.registry("RMSkipRCOnExceptions")
    }
}
impl mc_load::Io for Replay {
    fn delay_us(&mut self, microseconds: u32) -> Service<()> {
        // _nv049598rm(microseconds) is the delay the body calls.
        assert_eq!(self.call("_nv049598rm").arg(0), microseconds.into());
        Ok(())
    }
}
impl kernel_mc::InitServices for Replay {
    fn latency_timer_control(&mut self) -> Service<Result<u32, NvStatus>> {
        self.registry("PciLatencyTimerControl")
    }
    fn gpu_22f8_present(&mut self) -> Service<bool> {
        self.child(child::GPU_22F8)
    }
    fn register_nv013997(&mut self) -> Service<()> {
        let call = self.call("_nv046906rm");
        assert_eq!(
            (
                &call.args[1][..],
                &call.args[2][..],
                call.arg(3),
                call.arg(4)
            ),
            ("NvDebugDump", "_nv013997rm", 1, 0xf)
        );
        assert_eq!(call.args[5], "KernelMc");
        Ok(())
    }
}
impl kernel_mc::LoadServices for Replay {
    fn bus_type(&mut self) -> Service<u32> {
        Ok(self.call("_nv030428rm").value() as u32)
    }
    fn config_read32(&mut self, offset: u32) -> Service<Result<u32, NvStatus>> {
        let call = self.call("_nv031094rm");
        assert_eq!(call.arg(1), offset.into());
        Ok(match call.value() {
            0 => Ok(call.outs[0] as u32),
            status => Err(NvStatus(status as u32)),
        })
    }
    fn config_write32(&mut self, offset: u32, value: u32) -> Service<ExecutedStatus> {
        let call = self.call("_nv031264rm");
        assert_eq!((call.arg(1), call.arg(2)), (offset.into(), value.into()));
        executed(call.value())
    }
}
impl intr_init::Diagnostics for Replay {
    fn print(&mut self, line: u32, _value: u32) {
        panic!(
            "{}: Intr print {line:x} is not on the original's path",
            self.place()
        );
    }
    fn assert_failed(&mut self, _status: NvStatus, line: u32) {
        panic!(
            "{}: Intr assertion {line:x} is not on the original's path",
            self.place()
        );
    }
}
impl intr_init::PreInitServices for Replay {
    fn build_table_310(&mut self, flags: u32) -> Service<ExecutedStatus> {
        let call = self.call("_nv037657rm");
        assert_eq!(
            (&call.args[1][..], &call.args[2][..], call.arg(3)),
            ("Intr", "Intr+430", flags.into())
        );
        executed(call.value())
    }
    fn free(&mut self, _allocation: u64) -> Service<()> {
        self.unexpected("freeing an interrupt subtree")
    }
    fn next_intr_service(&mut self, cursor: &mut u32) -> Service<Option<u32>> {
        let call = self.call("_nv030645rm");
        assert_eq!(call.arg(2), 0x2271cc);
        *cursor = call.outs[0] as u32;
        Ok((call.result != "0").then_some(*cursor))
    }
    fn register_intr_service(
        &mut self,
        _child: u32,
        table: &mut [u8; intr_init::SERVICE_TABLE_BYTES],
    ) -> Service<()> {
        // The method at +18 of the child's table, whichever class it is.
        let call = self.any_call();
        assert_eq!(call.args[2], "Intr+450", "{}", call.name);
        for change in &call.mem {
            for (index, byte) in change.new.iter().enumerate() {
                let offset = change.offset as usize + index;
                if change.object == "Intr" && (0x450..0x450 + table.len()).contains(&offset) {
                    table[offset - 0x450] = *byte;
                }
            }
        }
        Ok(())
    }
    fn gpu_160(&mut self, _table: &mut [u8; intr_init::SERVICE_TABLE_BYTES]) -> Service<()> {
        // Bound to the empty body on GV100.
        let call = self.call("_nv031139rm");
        assert!(call.mem.is_empty());
        Ok(())
    }
    fn list_clear_15c0(&mut self) -> Service<()> {
        assert_eq!(self.call("_nv042691rm").args[0], "Intr+15c0");
        Ok(())
    }
}
impl intr_init::InitUnlockedServices for Replay {
    fn registry_dword(&mut self, name: &'static str) -> Service<Result<u32, NvStatus>> {
        self.registry(name)
    }
    fn gpu_mask(&mut self) -> Service<u32> {
        self.unexpected("the GPU mask")
    }
    fn next_gpu(&mut self, _mask: u32, _cursor: &mut u32) -> Service<Option<u32>> {
        self.unexpected("a GPU walk")
    }
    fn set_gpu_intr_3f5(&mut self, _instance: u32) -> Service<()> {
        self.unexpected("another GPU's Intr")
    }
}
impl timer::init::Io for Replay {
    fn system_time(&mut self) -> Service<SystemTime> {
        // _nv049684rm(&seconds, &microseconds).
        let call = self.call("_nv049684rm");
        Ok(SystemTime {
            seconds: call.outs[0] as u32,
            microseconds: call.outs[1] as u32,
        })
    }
    fn diagnostic(&mut self, _diagnostic: Diagnostic) -> Service<()> {
        self.unexpected("a timer diagnostic")
    }
}
impl TimerServices for Replay {
    fn nv006684_event_2520(&mut self) -> Service<ExecutedStatus> {
        let call = self.call("_nv006684rm");
        assert_eq!(
            (
                &call.args[0][..],
                &call.args[1][..],
                &call.args[3][..],
                &call.args[5][..]
            ),
            ("OBJTMR+2520", "OBJTMR", "OBJTMR", "_nv016382rm")
        );
        assert_eq!((call.arg(2), call.arg(4)), (0, 0));
        executed(call.value())
    }
}
impl bus_stage::Diagnostics for Replay {
    fn log(&mut self, _module: u32, _location: u32) -> Service<()> {
        self.unexpected("an OBJBUS log")
    }
    fn log_status(&mut self, _module: u32, _location: u32, _status: NvStatus) -> Service<()> {
        self.unexpected("an OBJBUS log")
    }
    fn log_bus_timeout(
        &mut self,
        _module: u32,
        _location: u32,
        _address: u32,
        _detail: u32,
        _bit0: u32,
    ) -> Service<()> {
        self.unexpected("an OBJBUS timeout log")
    }
    fn assert_failed(&mut self, _line: u32) -> Service<()> {
        self.unexpected("an OBJBUS assertion")
    }
    fn nv046747(&mut self, _status: NvStatus, _line: u32) -> Service<()> {
        self.unexpected("an OBJBUS assertion")
    }
    fn nv046752(&mut self, _level: u32, _status: NvStatus, _line: u32) -> Service<()> {
        self.unexpected("an OBJBUS assertion")
    }
}
impl bus_stage::PreInitServices for Replay {
    fn gpu_1f80_slot_168(&mut self, argument: u32) -> Service<ExecutedStatus> {
        // The GV100 function at slot 168 of the KernelBus object.
        let call = self.call("_nv039317rm");
        assert_eq!(
            (&call.args[1][..], call.arg(2)),
            ("KernelBus", argument.into())
        );
        executed(call.value())
    }
    fn gpu_1fb8_present(&mut self) -> Service<bool> {
        self.child(child::GPU_1FB8)
    }
    fn nv034073(&mut self, a: u32, b: u32, c: u32, d: u32) -> Service<ExecutedStatus> {
        let call = self.call("_nv034073rm");
        assert_eq!(call.args[1], "GraphicsManager");
        assert_eq!(
            [call.arg(2), call.arg(3), call.arg(4), call.arg(5)],
            [a.into(), b.into(), c.into(), d.into()]
        );
        // The result is a pointer the body ignores.
        Ok(ExecutedStatus::completed(NvStatus::OK))
    }
}
impl bus_stage::InitServices for Replay {
    fn gpu_slot_598(&mut self, index: u32) -> Service<ExecutedStatus> {
        // GPU+598 is _nv030482rm on GV100.
        let call = self.call("_nv030482rm");
        assert_eq!(call.args[1], format!("OBJBUS+{:x}", 0x470 + 0x30 * index));
        assert_eq!(call.arg(2), index.into());
        executed(call.value())
    }
}
impl bus_stage::LoadServices for Replay {
    fn nv030976(&mut self, region: u32) -> Service<ExecutedStatus> {
        let call = self.call("_nv030976rm");
        assert_eq!(call.arg(1), region.into());
        executed(call.value())
    }
    fn gpu_slot_5c8(&mut self, region: u32) -> Service<ExecutedStatus> {
        // GPU+5c8 is _nv030977rm on GV100; its result is ignored.
        let call = self.call("_nv030977rm");
        assert_eq!(call.arg(1), region.into());
        Ok(ExecutedStatus::completed(NvStatus::OK))
    }
    fn gpu_1f80_slot_4e8(&mut self) -> Service<ExecutedStatus> {
        self.unexpected("KernelBus slot 4e8")
    }
    fn bar2_instance_address(&mut self) -> Service<u64> {
        self.unexpected("the BAR2 instance block")
    }
    fn bar2_instance_aperture(&mut self) -> Service<u8> {
        self.unexpected("the BAR2 instance block")
    }
    fn nv039553(&mut self) -> Service<ExecutedStatus> {
        self.unexpected("the system-memory flush")
    }
    fn nv036619(&mut self) -> Service<bool> {
        Ok(self.call("_nv036619rm").value() & 0xff != 0)
    }
    fn gpu_22c8_11d8_present(&mut self) -> Service<bool> {
        Ok(self.children[&child::GPU_22C8] && self.lpwr_11d8)
    }
    fn nv019282(&mut self, id: u32, _byte: u8) -> Service<u8> {
        let call = self.call("_nv019282rm");
        assert_eq!(call.arg(2), id.into());
        Ok(call.outs[0] as u8)
    }
    fn nv019141(&mut self, id: u32, _byte: u8) -> Service<u8> {
        let call = self.call("_nv019141rm");
        assert_eq!(call.arg(2), id.into());
        Ok(call.outs[0] as u8)
    }
}
impl engine_bodies::Presence for Replay {
    fn is_present(&mut self, callback: &Callback) -> Service<bool> {
        Ok(self.observed[&callback.descriptor])
    }
    fn gpu_slot_128(&mut self, descriptor: u32) -> Service<bool> {
        Ok(self.default_present[&descriptor])
    }
}

/// The provider under test behind the dispatcher: `MoreEngines` for the
/// callbacks it has, compared with the original's run of the same callback;
/// the oracle's recorder (status 0) for every other one.
struct Checked {
    replay: Replay,
    states: States,
    timer_lists: engine_construct::TimerLists,
    locked: Rc<Cell<bool>>,
    events: Vec<String>,
    compared: Vec<(u32, Slot)>,
    state_bytes: usize,
}

impl Journal for Checked {
    fn journal(&mut self) -> &mut Vec<String> {
        &mut self.events
    }
}

/// `before` with the block's changes to bytes of the image applied in order.
fn expected_image(before: &Image, block: &Block) -> Image {
    let mut image = before.clone();
    for (by_body, change) in &block.changes {
        for (index, byte) in change.new.iter().enumerate() {
            let offset = change.offset + index as u32;
            match image
                .iter_mut()
                .find(|((object, at), _)| *object == change.object && *at == offset)
            {
                Some((_, slot)) => *slot = *byte,
                // Everything a body stores must be a field of the states.
                None => assert!(
                    !by_body,
                    "{:x} {}: the body changed {}+{offset:x}, which no state holds",
                    block.descriptor,
                    block.slot.name(),
                    change.object
                ),
            }
        }
    }
    image
}

impl Bodies for Checked {
    fn call(&mut self, callback: &Callback, flags: u32) -> Service<ExecutedStatus> {
        let index = self.replay.blocks.iter().position(|block| {
            block.descriptor == callback.descriptor && block.slot == callback.slot
        });
        let before = image(&self.states);
        if let Some(index) = index {
            self.replay.block = index;
            self.replay.cursor = 0;
        }
        let result = MoreEngines {
            first: engine_bodies::FirstEngines {
                platform: &mut self.replay,
                states: &mut self.states,
            },
            timer_lists: &self.timer_lists,
        }
        .call(callback, flags);
        let status = match (result, index) {
            (Ok(executed), Some(index)) => {
                let block = self.replay.blocks[index].clone();
                let name = format!("{:x} {}", block.descriptor, block.slot.name());
                assert_eq!(
                    self.replay.cursor,
                    block.events.len(),
                    "{name}: requests left over"
                );
                assert_eq!(executed.status().0, block.status, "{name}: status");
                assert_eq!(self.locked.get(), block.locked, "{name}: lock");
                assert_eq!(
                    (callback.binding.wrapper, callback.binding.body),
                    (block.wrapper, block.body),
                    "{name}"
                );
                // What the callees stored in fields of the states.
                for (by_body, change) in &block.changes {
                    if !by_body {
                        for (at, byte) in change.new.iter().enumerate() {
                            poke(
                                &mut self.states,
                                &change.object,
                                change.offset + at as u32,
                                *byte,
                            );
                        }
                    }
                }
                let expected = expected_image(&before, &block);
                let found = image(&self.states);
                for (key, byte) in &expected {
                    assert_eq!(found[key], *byte, "{name}: {}+{:x}", key.0, key.1);
                }
                self.state_bytes += expected.len();
                self.compared.push((callback.descriptor, callback.slot));
                executed.status().0
            }
            // The oracle's recorder: no body ran, status 0.
            (Err(_), None) => {
                assert_eq!(before, image(&self.states));
                0
            }
            (Ok(_), None) => panic!(
                "{:x} {} was answered, but the original run did not execute it",
                callback.descriptor,
                callback.slot.name()
            ),
            (Err(status), Some(_)) => panic!(
                "{:x} {}: no body ({status:?}), but the original run executed it",
                callback.descriptor,
                callback.slot.name()
            ),
        };
        self.events.push(format!(
            "callback {:x} {} {} {} {} {:x}",
            callback.descriptor,
            callback.slot.name(),
            callback.binding.wrapper,
            callback.binding.body,
            u8::from(self.locked.get()),
            status
        ));
        Ok(ExecutedStatus::completed(NvStatus(status)))
    }
    fn is_present(&mut self, callback: &Callback) -> Service<bool> {
        engine_bodies::Presence::is_present(&mut self.replay, callback)
    }
    fn gpu_slot_128(&mut self, descriptor: u32) -> Service<bool> {
        engine_bodies::Presence::gpu_slot_128(&mut self.replay, descriptor)
    }
}

fn checked(live: &Live, set: &EngineSet, locked: Rc<Cell<bool>>) -> Checked {
    let built: Constructed = engine_construct::tests::constructed(live);
    let children = [
        child::GPU_1EC0,
        child::GPU_1F70,
        child::GPU_1F80,
        child::GPU_1F90,
        child::GPU_1FB8,
        child::GPU_2068,
        child::GPU_20E8,
        child::GPU_2120,
        child::GPU_22C8,
        child::GPU_22F8,
    ]
    .into_iter()
    .map(|offset| (offset, child_present(set, offset).unwrap()))
    .collect();
    let lpwr_11d8 = live.foreign["gpu_22c8_11d8"]
        .as_ref()
        .is_some_and(|bytes| bytes.iter().any(|byte| *byte != 0));
    Checked {
        replay: Replay {
            blocks: live.blocks.clone(),
            block: 0,
            cursor: 0,
            children,
            gpu: built.gpu,
            intr_3f7: built.intr_3f7,
            selection_24e: built.timer_24e,
            mc_load_inputs: built.mc_load_inputs(set),
            lpwr_11d8,
            observed: live.observed.clone(),
            default_present: live.default_present.clone(),
            reads: 0,
            writes: 0,
            calls: 0,
        },
        timer_lists: built.timer_lists,
        states: built.states,
        locked,
        events: Vec::new(),
        compared: Vec::new(),
        state_bytes: 0,
    }
}

#[test]
#[ignore = "requires the engine live oracle"]
fn the_connected_bodies_do_what_the_original_does_inside_the_passes() {
    let live = load();
    let set = engine_construct::tests::set_of(&live);
    let locked = Rc::new(Cell::new(false));
    let provider = checked(&live, &set, locked.clone());
    let mut world = World::over(set, provider, locked);
    run_passes(&mut world);
    assert_eq!(world.unavailable, None);
    let provider = &world.recorder;
    // Every callback the original executed was executed here, and no other.
    let expected: Vec<(u32, Slot)> = live
        .blocks
        .iter()
        .map(|block| (block.descriptor, block.slot))
        .collect();
    assert_eq!(provider.compared, expected);
    assert_eq!(expected.len(), CONNECTED.len());
    for ((descriptor, slot), block) in expected.iter().zip(&live.blocks) {
        assert!(
            CONNECTED.contains(&(descriptor >> 8, *slot, block.body)),
            "{descriptor:x} {}",
            slot.name()
        );
    }
    // The whole walk: the same callbacks in the same order with the same
    // lock state and statuses, and the three passes return 0.
    let callbacks: Vec<&String> = provider
        .events
        .iter()
        .filter(|event| event.starts_with("callback "))
        .collect();
    assert_eq!(callbacks.len(), live.callbacks.len());
    for (found, expected) in callbacks.iter().zip(&live.callbacks) {
        assert_eq!(*found, expected);
    }
    let statuses: Vec<String> = provider
        .events
        .iter()
        .filter(|event| event.starts_with("status "))
        .map(|event| event.rsplit_once(' ').unwrap().0.to_string())
        .collect();
    let expected: Vec<String> = live
        .passes
        .iter()
        .map(|(pass, status)| format!("status {pass} {status:x}"))
        .collect();
    assert_eq!(statuses, expected);
    assert_eq!(live.passes, [(31220, 0), (31215, 0), (31217, 0)]);
    // Sizes of the comparison, so that an oracle that lost its content fails.
    let replay = &provider.replay;
    let total: usize = live.blocks.iter().map(|block| block.events.len()).sum();
    assert_eq!(replay.reads + replay.writes + replay.calls, total);
    assert!(replay.reads >= 11 && replay.writes >= 14 && replay.calls >= 100);
    assert!(provider.state_bytes > 23 * 4000);
    // A body symbol of another chip in a connected slot is not answered.
    let provider = &mut world.recorder;
    let other = MoreEngines {
        first: engine_bodies::FirstEngines {
            platform: &mut provider.replay,
            states: &mut provider.states,
        },
        timer_lists: &provider.timer_lists,
    }
    .call(&callback(KERNEL_FIFO, Slot::Load, 40426), 0);
    assert_eq!(
        other.map(|executed| executed.status()),
        Err(NvStatus::NOT_SUPPORTED)
    );
}

fn callback(class_id: u32, slot: Slot, body: u32) -> Callback {
    Callback {
        descriptor: class_id << 8,
        slot,
        binding: Binding {
            wrapper: 0,
            body,
            hal_slot: 0,
        },
    }
}

#[test]
fn timer_load_is_answered_only_for_empty_lists() {
    let empty = engine_construct::CONSTRUCTED_TIMER_LISTS;
    assert_eq!(
        timer_state_load(&empty, 0).map(|executed| executed.status()),
        Ok(NvStatus::OK)
    );
    // The flags argument is ignored by the original.
    assert_eq!(
        timer_state_load(&empty, 5).map(|executed| executed.status()),
        Ok(NvStatus::OK)
    );
    assert_eq!(
        timer_pre_init_locked(false).map(|executed| executed.status()),
        Ok(NvStatus::OK)
    );
    // The branch behind OBJTMR+24e has no oracle case.
    assert_eq!(
        timer_pre_init_locked(true).map(|executed| executed.status()),
        Err(NvStatus::NOT_SUPPORTED)
    );
    for (alarm_250, os_258) in [(true, false), (false, true), (true, true)] {
        let lists = engine_construct::TimerLists { alarm_250, os_258 };
        assert_eq!(
            timer_state_load(&lists, 0).map(|executed| executed.status()),
            Err(NvStatus::NOT_SUPPORTED)
        );
    }
}

#[test]
fn the_connected_list_names_each_callback_once_with_its_table_body() {
    for (index, (class_id, slot, body)) in CONNECTED.iter().enumerate() {
        assert!(!CONNECTED[..index].contains(&(*class_id, *slot, *body)));
        let class = crate::gpu::engine_set::class_of(class_id << 8).unwrap();
        assert_eq!(
            class.stage[slot.index()].map(|binding| binding.body),
            Some(*body),
            "{} {}",
            class.name,
            slot.name()
        );
    }
}
