/* SPDX-License-Identifier: MIT */
/* Self-contained 580.178.04 RM<->Modeset C ABI declarations for nvidia_rs_modeset_bridge.ko.
 * Type names, struct tags, field types, and function prototypes match the Linux
 * kernel ABI expected by stock nvidia-modeset.ko (580.178.04), enabling exact
 * CONFIG_MODVERSIONS genksyms CRC conformance without requiring external headers. */
#ifndef _NV_RS_MODESET_ABI_H_
#define _NV_RS_MODESET_ABI_H_

typedef unsigned char NvU8;
typedef unsigned int  NvU32;
typedef NvU8          NvBool;
typedef NvU32         NV_STATUS;

#define NV_MAX_GPUS 32

typedef struct {
    NvU32 gpu_id;

    struct {
        NvU32 domain;
        NvU8  bus, slot, function;
    } pci_info;

    NvBool needs_numa_setup;
    void *os_device_ptr;
} nv_gpu_info_t;

#define NV_RM_PAGE_SHIFT 12
#define NV_RM_PAGE_SIZE  (1 << NV_RM_PAGE_SHIFT)
#define NV_STACK_SIZE    (NV_RM_PAGE_SIZE * 3)

typedef struct nvidia_stack_s {
    NvU32 size;
    void *top;
    NvU8  stack[NV_STACK_SIZE-16] __attribute__ ((aligned(16)));
} nvidia_stack_t;

typedef struct nvidia_stack_s *nvidia_modeset_stack_ptr;

typedef struct {
    void (*suspend)(NvU32 gpu_id);
    void (*resume)(NvU32 gpu_id);
    void (*remove)(NvU32 gpu_id);
    void (*probe)(const nv_gpu_info_t *gpu_info);
} nvidia_modeset_callbacks_t;

typedef struct {
    const char *version_string;

    struct {
        NvBool allow_write_combining;
    } system_info;

    int (*alloc_stack)(nvidia_modeset_stack_ptr *sp);
    void (*free_stack)(nvidia_modeset_stack_ptr sp);
    NvU32 (*enumerate_gpus)(nv_gpu_info_t *gpu_info);
    int (*open_gpu)(NvU32 gpu_id, nvidia_modeset_stack_ptr sp);
    void (*close_gpu)(NvU32 gpu_id, nvidia_modeset_stack_ptr sp);
    void (*op)(nvidia_modeset_stack_ptr sp, void *ops_cmd);
    int (*set_callbacks)(const nvidia_modeset_callbacks_t *cb);
} nvidia_modeset_rm_ops_t;

NV_STATUS nvidia_get_rm_ops(nvidia_modeset_rm_ops_t *rm_ops);

#endif /* _NV_RS_MODESET_ABI_H_ */
