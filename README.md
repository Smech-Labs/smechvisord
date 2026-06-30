# smechvisord

SmechVisor is a sovereign, bare-metal hypervisor OS built on a stripped-down
fork of SmechOS. This repository contains the entire software stack:

- **`daemon/`** — `smechvisord`, the Rust/Axum control plane daemon
- **`web/`** — the dashboard UI (dark industrial theme, vanilla HTML/CSS/JS)
- **`openrc/`** — OpenRC init scripts for `smechvisord` and `vhost-user-gpu`
- **`build-smechvisor.sh`** — SmechDeploy integration build script

## Architecture

```
Browser  ──HTTP──▶  smechvisord (Axum, port 8080)
                        │
                        ├── /api/node        ← /proc/cpuinfo, /proc/meminfo
                        ├── /api/vms         ← cloud-hypervisor processes
                        ├── /api/iommu       ← /sys/kernel/iommu_groups
                        ├── /api/vfio        ← modprobe vfio-pci
                        ├── /api/reboot-uefi ← EFI OsIndications variable
                        └── /               ← ServeDir (web/)

cloud-hypervisor ──▶ /dev/kvm  (direct, no QEMU, no libvirt)
vhost-user-gpu   ──▶ /run/smechvisord/vhost-user-gpu.sock  (VirtIO ID 16)
```

## Building

### Daemon

```bash
cd daemon
cargo build --release
# binary: daemon/target/release/smechvisord
```

### SmechDeploy integration

```bash
SMECH_TARGET=/mnt/smechvisor bash build-smechvisor.sh
```

This compiles the daemon, installs it into `$SMECH_TARGET/usr/sbin/`,
copies web assets to `/usr/share/smechvisord/web/`, installs the OpenRC
init scripts, and configures the default runlevel.

## Running (development)

```bash
# Serve web assets from the local web/ directory
SMECHVISORD_WEB_DIR=./web SMECHVISORD_BIND=127.0.0.1:8080 \
    ./daemon/target/release/smechvisord
```

Open `http://localhost:8080` in a browser.

## API

| Method | Path              | Description                          |
|--------|-------------------|--------------------------------------|
| GET    | /api/node         | CPU, RAM, KVM status, uptime         |
| GET    | /api/vms          | List running VMs                     |
| POST   | /api/vms          | Launch a VM via cloud-hypervisor     |
| DELETE | /api/vms/:id      | Stop a VM                            |
| GET    | /api/iommu        | VT-x/AMD-V and IOMMU group status    |
| POST   | /api/reboot-uefi  | Write EFI OsIndications and reboot   |
| GET    | /api/vfio         | Global PCIe passthrough state        |
| POST   | /api/vfio         | Toggle vfio-pci (IOMMU gated)        |

### VM launch payload

```json
{
  "name":       "smechos-node-01",
  "cpu_cores":  4,
  "ram_mb":     4096,
  "disk_path":  "/var/lib/smechvisord/vms/node01.img"
}
```

Launched as:

```
cloud-hypervisor \
  --cpus boot=4 \
  --memory size=4096M \
  --disk path=/var/lib/smechvisord/vms/node01.img,direct=on \
  --api-socket /run/smechvisord/vm-<uuid>.sock \
  --gpu socket=/run/smechvisord/vhost-user-gpu.sock,id=gpu0 \
  --serial tty \
  --console off
```

`direct=on` uses io_uring `O_DIRECT` for raw block I/O.
The `--gpu` flag binds VirtIO device ID 16 to the `vhost-user-gpu` socket.

## PCIe Passthrough (VFIO)

Enable IOMMU in the kernel cmdline before toggling VFIO in the UI:

```
# Intel
intel_iommu=on iommu=pt

# AMD
amd_iommu=on iommu=pt
```

The VFIO toggle in the Settings view checks `/sys/kernel/iommu_groups`,
`/proc/cpuinfo`, and `/proc/cmdline` before allowing the toggle. If IOMMU
is not active, a warning modal appears with an option to reboot directly
into UEFI firmware settings.

## OpenRC Services

Both services are wired into the `default` runlevel by `build-smechvisor.sh`.
`vhost-user-gpu` is ordered before `smechvisord` via `before smechvisord`
in its dependency block.

```bash
# Manual control
rc-service vhost-user-gpu start
rc-service smechvisord start

# Status
rc-service smechvisord status
```

## License

MIT
