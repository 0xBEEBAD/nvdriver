#!/usr/bin/env python3
"""Compiler-exact C-header parity oracle comparing nvdriver's 620.70.06 GSP-RM
constants, MCTP/NVDM bitfields, GMCAPI_HEADER, GspFwWprMeta, and RPC enums
directly against /home/geodd/open-gpu-kernel-modules (620.70.06).
"""
import json
import os
import subprocess
import sys
import tempfile

OPEN_GPU_ROOT = os.environ.get("OPEN_GPU_ROOT", "/home/geodd/open-gpu-kernel-modules")

C_PROBE = r"""
#include <stdio.h>
#include <stdint.h>
#include <stddef.h>

typedef uint8_t  NvU8;
typedef uint16_t NvU16;
typedef uint32_t NvU32;
typedef uint64_t NvU64;
typedef uint32_t NV_STATUS;
typedef size_t   NvLength;
typedef uint8_t  NvBool;
#define NV_INLINE inline
#define NV_ABI_STABLE
#define NVBIT(n) (1U << (n))
#define NV_OFFSETOF(s, m) offsetof(s, m)
#define ct_assert(x) _Static_assert(x, #x)
#define DRF_SHIFT(drf) (0 ? drf)
#define DRF_MASK(drf) (0xFFFFFFFFU >> (31 - ((1 ? drf) - (0 ? drf))))
#define REF_NUM(drf, n) (((NvU32)(n) & DRF_MASK(drf)) << DRF_SHIFT(drf))
#define REF_DEF(drf, d) REF_NUM(drf, drf##d)
#define REF_VAL(drf, v) (((NvU32)(v) >> DRF_SHIFT(drf)) & DRF_MASK(drf))

#include "mctp_format.h"
#include "nvdm_format.h"
#include "gsp/gsp_fw_wpr_meta.h"
#include "vgpu/rpc_global_enums.h"
#include "gmcapi/gmcapi_base.h"

int main(void) {
    printf("{\n");
    printf("  \"mctp_transport_1_1_0_0_0\": %u,\n", mctpCreateTransportHeader(1, 1, 0, 0, 0));
    printf("  \"mctp_nvdm_rm_rpc\": %u,\n", mctpCreateNvdmHeader(NVDM_TYPE_RM_RPC));
    printf("  \"mctp_nvdm_gmcapi\": %u,\n", mctpCreateNvdmHeader(NVDM_TYPE_GMCAPI));
    printf("  \"nvdm_type_rm_rpc\": %u,\n", (unsigned)NVDM_TYPE_RM_RPC);
    printf("  \"nvdm_type_gmcapi\": %u,\n", (unsigned)NVDM_TYPE_GMCAPI);
    printf("  \"sizeof_gmcapi_header\": %zu,\n", sizeof(GMCAPI_HEADER));
    printf("  \"gmcapi_cmd_gsp_init\": %u,\n", (unsigned)GMCAPI_CMD_GSP_INIT);
    printf("  \"gmcapi_cmd_exec_bl\": %u,\n", (unsigned)GMCAPI_CMD_EXEC_GENERIC_BOOTLOADER);
    printf("  \"gmcapi_cmd_exec_hs\": %u,\n", (unsigned)GMCAPI_CMD_EXEC_HS_BINARY);
    printf("  \"gmcapi_cmd_suspend\": %u,\n", (unsigned)GMCAPI_CMD_GSP_SUSPEND);
    printf("  \"gmcapi_cmd_resume_done\": %u,\n", (unsigned)GMCAPI_CMD_GSP_RESUME_DONE);
    printf("  \"gmcapi_resp_flag\": %u,\n", (unsigned)GMCAPI_HEADER_COMMAND_FLAGS_RESPONSE);
    printf("  \"sizeof_wpr_meta\": %zu,\n", sizeof(GspFwWprMeta));
    printf("  \"offsetof_paging_config\": %zu,\n", offsetof(GspFwWprMeta, pagingConfig));
    printf("  \"wpr_flag_nvle\": %u,\n", (unsigned)GSP_FW_FLAGS_MULTI_GPU_NVLE_ENABLED);
    printf("  \"rpc_num_functions\": %u,\n", (unsigned)NV_VGPU_MSG_FUNCTION_NUM_FUNCTIONS);
    printf("  \"rpc_num_events\": %u,\n", (unsigned)NV_VGPU_MSG_EVENT_NUM_EVENTS);
    printf("  \"rpc_bind_bar2\": %u,\n", (unsigned)NV_VGPU_MSG_EVENT_BIND_BAR2);
    printf("  \"rpc_send_guest_stun\": %u\n", (unsigned)NV_VGPU_MSG_FUNCTION_SEND_GUEST_STUN_COMPLETION);
    printf("}\n");
    return 0;
}
"""

EXPECTED_RUST = {
    "mctp_transport_1_1_0_0_0": 0xC0000001,
    "mctp_nvdm_rm_rpc": 0x2510DE7E,
    "mctp_nvdm_gmcapi": 0x2610DE7E,
    "nvdm_type_rm_rpc": 0x25,
    "nvdm_type_gmcapi": 0x26,
    "sizeof_gmcapi_header": 40,
    "gmcapi_cmd_gsp_init": 0x00010001,
    "gmcapi_cmd_exec_bl": 0x00010002,
    "gmcapi_cmd_exec_hs": 0x00010003,
    "gmcapi_cmd_suspend": 0x00010004,
    "gmcapi_cmd_resume_done": 0x00010005,
    "gmcapi_resp_flag": 0x01000000,
    "sizeof_wpr_meta": 256,
    "offsetof_paging_config": 0xF2,
    "wpr_flag_nvle": 8,
    "rpc_num_functions": 233,
    "rpc_num_events": 0x102E,
    "rpc_bind_bar2": 0x1024,
    "rpc_send_guest_stun": 232,
}


def main() -> int:
    if not os.path.isdir(OPEN_GPU_ROOT):
        print(json.dumps({"passed": False, "error": f"missing {OPEN_GPU_ROOT}"}))
        return 1
    with tempfile.TemporaryDirectory() as td:
        src = os.path.join(td, "probe.c")
        exe = os.path.join(td, "probe")
        with open(src, "w", encoding="utf-8") as f:
            f.write(C_PROBE)
        cmd = [
            "gcc",
            "-O2",
            f"-I{OPEN_GPU_ROOT}/src/nvidia/arch/nvalloc/common/inc",
            f"-I{OPEN_GPU_ROOT}/src/nvidia/inc/kernel",
            f"-I{OPEN_GPU_ROOT}/src/nvidia/interface",
            src,
            "-o",
            exe,
        ]
        res = subprocess.run(cmd, capture_output=True, text=True)
        if res.returncode != 0:
            print(json.dumps({"passed": False, "gcc_stderr": res.stderr}))
            return 1
        out = subprocess.check_output([exe], text=True)
        c_vals = json.loads(out)

    diffs = []
    for k, want in EXPECTED_RUST.items():
        got = c_vals.get(k)
        if got != want:
            diffs.append({"field": k, "rust": want, "c_620": got})

    result = {
        "name": "gsp_620_70_06_c_header_parity",
        "passed": len(diffs) == 0,
        "checked_fields": len(EXPECTED_RUST),
        "diffs": diffs,
    }
    print(json.dumps(result, indent=2))
    return 0 if not diffs else 1


if __name__ == "__main__":
    sys.exit(main())
