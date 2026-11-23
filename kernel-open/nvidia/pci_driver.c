// SPDX-License-Identifier: GPL-2.0
/* Opt-in ownership path. A bound PCI device is not a CUDA-ready GPU. */
#include <linux/pci.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/slab.h>
#include <linux/string.h>
#include "pci_adapter.h"
#include "pci_driver.h"
#include "gpu_owner.h"
#include "rmapi_node.h"
extern bool nv_rs_pci_admitted(u8 class, u32 subclass, u16 vendor, u16 device,
                               u16 subvendor, u16 subdevice);
static char *pci_target = "";
module_param(pci_target, charp, 0400);
MODULE_PARM_DESC(pci_target, "Explicit BDF for ownership/bring-up; empty acquires no GPUs");
/* Register reads for the RM API device node: the locked BAR0 read of the PCI lease. The
 * node only reads (rmapi_node.h); the lease reference taken at probe is dropped by it. */
static int nv_rs_rmapi_read32(void *cookie, u64 offset, u32 *value)
{
    return nv_rs_pci_read32(cookie, offset, value);
}
static void nv_rs_rmapi_release(void *cookie)
{
    nv_rs_pci_put(cookie);
}
static int nv_rs_probe(struct pci_dev *pdev, const struct pci_device_id *id)
{
    struct nv_rs_gpu_owner *owner;
    struct nv_rs_pci *lease;
    struct nv_rs_probe_info info;
    int error;
    (void)id;
    if (!pci_target[0] || strcmp(pci_target, pci_name(pdev))) return -ENODEV;
    if (!nv_rs_pci_admitted((pdev->class >> 16) & 0xff,
            (pdev->class >> 8) & 0xff, pdev->vendor, pdev->device,
            pdev->subsystem_vendor, pdev->subsystem_device)) return -ENODEV;
    error = nv_rs_pci_open(pdev, &lease);
    if (error) return error;
    error = nv_rs_pci_read32(lease, 0, &info.boot0);
    if (error) goto fail_lease;
    error = nv_rs_pci_read32(lease, 4, &info.boot1);
    if (error) goto fail_lease;
    error = nv_rs_pci_read32(lease, 0xa00, &info.boot42);
    if (error) goto fail_lease;
    if ((info.boot0 & info.boot42) == U32_MAX) {
        error = -ENODEV; goto fail_lease;
    }
    info.vendor = pdev->vendor; info.device = pdev->device;
    info.subvendor = pdev->subsystem_vendor; info.subdevice = pdev->subsystem_device;
    error = nv_rs_gpu_owner_create(lease, &info, &owner);
    if (error) goto fail_lease;
    error = nv_rs_gpu_owner_register_open(owner);
    if (error) {
        nv_rs_gpu_owner_remove(owner);
        return error;
    }
    pci_set_drvdata(pdev, owner);
    /* RM API inventory (NV_ESC_CARD_INFO, probed ids). Failure only hides the GPU there. */
    error = nv_rs_rmapi_node_gpu_add(pdev, info.boot0);
    if (error < 0)
        dev_warn(&pdev->dev, "not listed on the RM API control node (%d)\n", error);
    else if (nv_rs_pci_get(lease) &&
             nv_rs_rmapi_node_gpu_reader(pdev, nv_rs_rmapi_read32, nv_rs_rmapi_release, lease))
        nv_rs_pci_put(lease);
    dev_info(&pdev->dev, "Rust PCI/DMA preparation complete; engine initialization and CUDA unavailable\n");
    return 0;
fail_lease:
    nv_rs_pci_mark_removed(lease);
    nv_rs_pci_put(lease);
    return error;
}
static void nv_rs_remove(struct pci_dev *pdev)
{
    struct nv_rs_gpu_owner *owner = pci_get_drvdata(pdev);
    if (!owner) return;
    /* No engines/IRQs are active during current preparation. Future runtime
     * must quiesce them before this final driver-reference handoff. */
    nv_rs_rmapi_node_gpu_remove(pdev);
    pci_set_drvdata(pdev, NULL);
    nv_rs_gpu_owner_remove(owner);
}

static const struct pci_device_id nv_rs_ids[] = {
    { .vendor = 0x10de, .device = PCI_ANY_ID, .subvendor = PCI_ANY_ID,
      .subdevice = PCI_ANY_ID, .class = PCI_BASE_CLASS_DISPLAY << 16,
      .class_mask = 0xff0000 },
    {0}
};
/* No MODULE_DEVICE_TABLE: do not autoload/compete for devices by product list. */
static struct pci_driver nv_rs_driver = {
    .name = "nvidia_rs", .id_table = nv_rs_ids,
    .probe = nv_rs_probe, .remove = nv_rs_remove,
};
int nv_rs_pci_driver_register(void)
{
    int error;
    error = nv_rs_gpu_owner_queue_init();
    if (error) return error;
    error = pci_register_driver(&nv_rs_driver);
    if (error) nv_rs_gpu_owner_queue_destroy();
    return error;
}
void nv_rs_pci_driver_unregister(void)
{
    pci_unregister_driver(&nv_rs_driver);
    /* External GPU leases pin the module. Base-only removal may queue cleanup
     * during exit; the owner queue waits for every pending timer/worker owner. */
    nv_rs_gpu_owner_queue_destroy();
}
