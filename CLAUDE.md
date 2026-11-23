# nvidia-driver-rs: machine safety rules

This machine (geodd03, eight Tesla V100s) is in a data center. A hang that needs a hard power
cycle costs about four hours of human response time. These rules come from two incidents on
2026-11-18 and 2026-11-19 (details in `HANDOFF.md` and `reports/incident-2026-11-19-reboot-hang.md`).
They apply to every agent and subagent working in this directory. Put them in every subagent brief
that could touch hardware or the original driver.

## What went wrong

1. A PCI bus reset of one GPU (`echo 1 > /sys/bus/pci/devices/<bdf>/reset`) left the card
   un-posted. The original `nvidia` driver then failed its next first open and crashed in its own
   cleanup path, inside its kernel thread `nv_open_q`.
2. That thread died holding the driver's locks. Every later open of any `/dev/nvidia*` node, on all
   eight GPUs, blocked forever in uninterruptible sleep (state `D`).
3. A normal `sudo reboot` was then issued. systemd (PID 1) stopped responding seconds later, while
   it was stopping the login session that contained the stuck processes. It never stopped another
   unit, so the reboot never happened. sshd and cron kept running for 50 minutes, but new logins
   timed out. Only a power cycle recovered the machine.

The exact kernel wait PID 1 was stuck in is not known; nothing recorded its stack. A normal reboot
did work the day before, when a user process (not the driver's kernel thread) had crashed. Do not
rely on that.

## Never do these

- Never reset a GPU through sysfs (`.../reset`, `.../remove` + rescan) or with `setpci` bridge
  resets. The original driver cannot recover from it on this board.
- Never trace the original driver with `mmiotrace` across a workload. It oopses on page-crossing
  copies. Any mmiotrace needs the user's explicit confirmation.
- Never run `reboot`, `shutdown`, `systemctl reboot` or `poweroff` yourself. Rebooting is the
  user's decision. If you believe a reboot is needed, say so and give them the procedure below.
- Never run a hardware experiment whose failure mode is "the original driver cannot initialize
  this GPU afterwards" without first telling the user that the cost of failure is a reboot that
  may hang, and getting a yes for that specific experiment. The standing approval for bring-up
  levels on `0000:b3:00.0` does not cover this.

## Before any action that touches a GPU or the original driver

1. Check the driver is healthy: `cat /proc/sys/kernel/tainted` shows no new oops bit, and
   `ps -eo stat,comm | grep -E '^D.*(nv_open_q|nvidia)'` prints nothing.
2. If either check fails, stop all GPU work. Do not run `nvidia-smi`, CUDA programs,
   `tools/post_reboot.sh`, `tools/gpu_binding.py` or anything else that opens `/dev/nvidia*`:
   each one becomes another unkillable process. Report to the user.
3. Give every command that opens `/dev/nvidia*` its own short `timeout`, run it in the
   foreground, and check the result before the next step. A command that times out is a stop
   signal, not something to retry.
4. Bring-up levels: validate first (`tools/validate_all.sh`), run only through
   `BRINGUP=<n> sh tools/post_reboot.sh --first-open`, one GPU (`0000:b3:00.0`), baseline before
   and after. If a baseline fails, stop and report.

## If the original driver has oopsed or its opens hang

Tell the user plainly, and give them this. Do not run it yourself.

- A normal reboot may hang systemd. Use the kernel's emergency path instead, from a root shell
  that is **already open** (new SSH logins may time out):

  ```sh
  sudo sh tools/emergency_reboot.sh --confirm
  ```

  It asks the kernel to sync and remount filesystems read-only, then restarts immediately through
  `/proc/sysrq-trigger`, without going through systemd or the driver's shutdown hooks.
- Before rebooting, if there is time, save evidence for root-causing:
  `sudo sh tools/emergency_reboot.sh --capture` writes all task stacks and PID 1's stack to
  `reports/`.
- Keep one root shell open in a separate SSH session for the whole duration of any hardware
  experiment, so the emergency path stays reachable.
- After the machine is back: `sh tools/post_reboot.sh` (health check only), then continue.

## Machine hardening in place (configured 2026-11-19 with the user's approval)

These make a failure cheaper. They do not make the rules above optional.

- **Kernel oops now restarts the machine.** `/etc/sysctl.d/90-panic-on-oops.conf` sets
  `kernel.panic_on_oops=1` and `kernel.panic=30`. An oops in any driver, including `nvidia_rs`
  during the live smoke or a bring-up run, panics the kernel and the machine restarts by itself
  about 30 seconds later. Every session and agent on the machine is lost when that happens, so
  write results to disk as you go and keep `HANDOFF.md` current before each hardware run.
- **Hardware watchdog.** `ipmi_watchdog` is loaded at boot and systemd pets it
  (`/etc/systemd/system.conf.d/10-watchdog.conf`, `RuntimeWatchdogSec=10min`). If PID 1 hangs
  again, the BMC hard-resets the machine within 10 minutes. Check it with
  `sudo ipmitool mc watchdog get` ("Started/Running", action "Hard Reset").
- **Crash dumps.** `kdump-tools` is installed with `crashkernel=512M-:512M`; it is active only
  from the first boot after 2026-11-19 (`kdump-config show` says "ready to kdump"). Dumps land in
  `/var/crash`. Read the dump's `dmesg` before repeating whatever caused it.
- **BMC access.** `ipmitool` is installed. `sudo ipmitool chassis power reset` works from the
  machine itself even when systemd is hung. Power control from another host needs the BMC's
  network address and credentials, which only the user has.

Do not change, disarm or work around any of these. If one of them fires, the first job of the
next session is to find out why (`/var/crash`, `journalctl -b -1`, `sudo ipmitool sel elist`)
and record it in `HANDOFF.md` before any further hardware work.
