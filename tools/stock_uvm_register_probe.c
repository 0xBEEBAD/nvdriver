/* Standalone C probe for stock nvidia-uvm.ko UVM_INITIALIZE + UVM_REGISTER_GPU
 * on top of nvidia_rs.ko + nvidia_rs_uvm_bridge.ko.
 *
 * Build: cc -O2 -Wall -Wextra tools/stock_uvm_register_probe.c -o target/hardware-hello/stock-uvm-register-probe
 * Run:   target/hardware-hello/stock-uvm-register-probe [/dev/stock-nvidia-uvm]
 */
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

#define NV_IOCTL_MAGIC 'F'
#define NV_ESC_RM_ALLOC    0x2b
#define NV_ESC_RM_CONTROL  0x2a
#define NV_ESC_RM_FREE     0x29

#define UVM_INITIALIZE     0x30000001U
#define UVM_REGISTER_GPU   37U
#define UVM_UNREGISTER_GPU 38U

typedef struct {
    uint32_t hRoot;
    uint32_t hObjectParent;
    uint32_t hObjectNew;
    uint32_t hClass;
    uint64_t pAllocParms;
    uint32_t paramsSize;
    uint32_t status;
} nv_rm_alloc_t;

typedef struct {
    uint32_t hClient;
    uint32_t hObject;
    uint32_t cmd;
    uint32_t flags;
    uint64_t params;
    uint32_t paramsSize;
    uint32_t status;
} nv_rm_control_t;

typedef struct {
    uint32_t hRoot;
    uint32_t hObjectParent;
    uint32_t hObjectOld;
    uint32_t status;
} nv_rm_free_t;

typedef struct {
    uint32_t deviceId;
    uint32_t hClientShare;
    uint32_t hTargetClient;
    uint32_t hTargetDevice;
    uint32_t flags;
    uint32_t pad;
    uint64_t vaSpaceSize;
    uint64_t vaStartInternal;
    uint64_t vaLimitInternal;
    uint32_t vaMode;
    uint32_t pad2;
} nv0080_alloc_t;

typedef struct {
    uint32_t subDeviceId;
} nv2080_alloc_t;

typedef struct {
    uint32_t index;
    uint32_t flags;
    uint32_t length;
    uint8_t  data[256];
} nv2080_gid_info_t;

typedef struct {
    uint64_t flags;
    uint32_t rmStatus;
    uint32_t pad;
} uvm_init_params_t;

typedef struct {
    uint8_t  gpu_uuid[16];
    uint8_t  numaEnabled;
    uint8_t  pad0[3];
    int32_t  numaNodeId;
    int32_t  rmCtrlFd;
    uint32_t hClient;
    uint32_t hSmcPartRef;
    uint32_t rmStatus;
} uvm_register_gpu_params_t;

typedef struct {
    uint8_t  gpu_uuid[16];
    uint32_t rmStatus;
} uvm_unregister_gpu_params_t;

static int rm_alloc(int ctl, uint32_t root, uint32_t parent, uint32_t obj,
                    uint32_t cls, void *parms, uint32_t sz, uint32_t *out_obj)
{
    nv_rm_alloc_t req;
    memset(&req, 0, sizeof(req));
    req.hRoot = root;
    req.hObjectParent = parent;
    req.hObjectNew = obj;
    req.hClass = cls;
    req.pAllocParms = (uint64_t)(uintptr_t)parms;
    req.paramsSize = sz;
    if (ioctl(ctl, _IOWR(NV_IOCTL_MAGIC, NV_ESC_RM_ALLOC, nv_rm_alloc_t), &req) < 0) {
        fprintf(stderr, "RM_ALLOC(0x%x) ioctl failed: %s\n", cls, strerror(errno));
        return -1;
    }
    if (req.status != 0) {
        fprintf(stderr, "RM_ALLOC(0x%x) status=0x%x\n", cls, req.status);
        return -1;
    }
    if (out_obj)
        *out_obj = req.hObjectNew;
    return 0;
}

int main(int argc, char **argv)
{
    const char *uvm_path = (argc > 1) ? argv[1] : "/dev/stock-nvidia-uvm";
    int ctl = open("/dev/nvidiactl", O_RDWR);
    if (ctl < 0) {
        perror("open /dev/nvidiactl");
        return 1;
    }
    /* Opening /dev/nvidia0 activates GV100 and registers its fuse-derived UUID. */
    int gpu_fd = open("/dev/nvidia0", O_RDWR);
    if (gpu_fd < 0) {
        perror("open /dev/nvidia0");
        close(ctl);
        return 1;
    }

    uint32_t hClient = 0;
    if (rm_alloc(ctl, 0, 0, 0, 0x0041, NULL, 0, &hClient) != 0) {
        close(gpu_fd);
        close(ctl);
        return 2;
    }

    nv0080_alloc_t dev_p;
    memset(&dev_p, 0, sizeof(dev_p));
    dev_p.deviceId = 0;
    uint32_t hDevice = 0x80000001U;
    if (rm_alloc(ctl, hClient, hClient, hDevice, 0x0080, &dev_p, sizeof(dev_p), NULL) != 0) {
        close(gpu_fd);
        close(ctl);
        return 3;
    }

    nv2080_alloc_t sub_p;
    memset(&sub_p, 0, sizeof(sub_p));
    sub_p.subDeviceId = 0;
    uint32_t hSubdev = 0x20800001U;
    if (rm_alloc(ctl, hClient, hDevice, hSubdev, 0x2080, &sub_p, sizeof(sub_p), NULL) != 0) {
        close(gpu_fd);
        close(ctl);
        return 4;
    }

    nv2080_gid_info_t gid;
    memset(&gid, 0, sizeof(gid));
    gid.index = 0;
    gid.flags = 0x0; /* ASCII "GPU-xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx" or binary */
    gid.length = sizeof(gid.data);
    nv_rm_control_t ctrl;
    memset(&ctrl, 0, sizeof(ctrl));
    ctrl.hClient = hClient;
    ctrl.hObject = hSubdev;
    ctrl.cmd = 0x2080014aU; /* NV2080_CTRL_CMD_GPU_GET_GID_INFO */
    ctrl.params = (uint64_t)(uintptr_t)&gid;
    ctrl.paramsSize = sizeof(gid);
    if (ioctl(ctl, _IOWR(NV_IOCTL_MAGIC, NV_ESC_RM_CONTROL, nv_rm_control_t), &ctrl) < 0 ||
        ctrl.status != 0) {
        fprintf(stderr, "GET_GID_INFO failed: errno=%d status=0x%x\n", errno, ctrl.status);
        close(gpu_fd);
        close(ctl);
        return 5;
    }

    uint8_t uuid_bin[16];
    memset(uuid_bin, 0, sizeof(uuid_bin));
    if (memcmp(gid.data, "GPU-", 4) == 0) {
        const char *p = (const char *)gid.data + 4;
        int out_i = 0;
        while (*p && out_i < 16) {
            if (*p == '-') {
                p++;
                continue;
            }
            unsigned int byte = 0;
            if (sscanf(p, "%2x", &byte) != 1)
                break;
            uuid_bin[out_i++] = (uint8_t)byte;
            p += 2;
        }
    } else {
        memcpy(uuid_bin, gid.data, 16);
    }

    printf("GPU0 UUID (bin): ");
    for (int i = 0; i < 16; i++)
        printf("%02x", uuid_bin[i]);
    printf("\n");
    fflush(stdout);

    int uvm = open(uvm_path, O_RDWR);
    if (uvm < 0) {
        fprintf(stderr, "open %s failed: %s\n", uvm_path, strerror(errno));
        close(gpu_fd);
        close(ctl);
        return 6;
    }

    uvm_init_params_t init_p;
    memset(&init_p, 0, sizeof(init_p));
    int rc = ioctl(uvm, UVM_INITIALIZE, &init_p);
    printf("UVM_INITIALIZE: rc=%d errno=%d rmStatus=0x%x\n", rc, (rc < 0 ? errno : 0), init_p.rmStatus);
    fflush(stdout);
    if (rc < 0 || init_p.rmStatus != 0) {
        close(uvm);
        close(gpu_fd);
        close(ctl);
        return 7;
    }

    uvm_register_gpu_params_t reg_p;
    memset(&reg_p, 0, sizeof(reg_p));
    memcpy(reg_p.gpu_uuid, uuid_bin, 16);
    reg_p.rmCtrlFd = -1;
    rc = ioctl(uvm, UVM_REGISTER_GPU, &reg_p);
    printf("UVM_REGISTER_GPU: rc=%d errno=%d rmStatus=0x%x numaEnabled=%u numaNodeId=%d\n",
           rc, (rc < 0 ? errno : 0), reg_p.rmStatus, reg_p.numaEnabled, reg_p.numaNodeId);
    fflush(stdout);

    int ret = (rc == 0 && reg_p.rmStatus == 0) ? 0 : 8;
    if (ret == 0) {
        uvm_unregister_gpu_params_t unreg_p;
        memset(&unreg_p, 0, sizeof(unreg_p));
        memcpy(unreg_p.gpu_uuid, uuid_bin, 16);
        int urc = ioctl(uvm, UVM_UNREGISTER_GPU, &unreg_p);
        printf("UVM_UNREGISTER_GPU: rc=%d rmStatus=0x%x\n", urc, unreg_p.rmStatus);
        fflush(stdout);
    }

    close(uvm);
    nv_rm_free_t fr;
    memset(&fr, 0, sizeof(fr));
    fr.hRoot = hClient;
    fr.hObjectParent = hClient;
    fr.hObjectOld = hClient;
    (void)ioctl(ctl, _IOWR(NV_IOCTL_MAGIC, NV_ESC_RM_FREE, nv_rm_free_t), &fr);
    close(gpu_fd);
    close(ctl);
    return ret;
}
