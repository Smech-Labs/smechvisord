#!/bin/bash
# SmechDeploy integration script -- SmechVisor profile
# Compiles and installs the smechvisord daemon, web assets, and OpenRC
# init scripts into $SMECH_TARGET.
#
# Usage:
#   SMECH_TARGET=/mnt/smechvisor bash build-smechvisor.sh
#
# Requires: cargo, Rust toolchain, root (for make install into SMECH_TARGET)
set -e

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
export SMECH_TARGET="${SMECH_TARGET:-/mnt/smechvisor}"

echo "[smechvisor] SMECH_TARGET = $SMECH_TARGET"

# ── Profile: minimal OpenRC environment ───────────────────────────────────────
#
# SmechVisor runs a stripped-down SmechOS base: no display manager, no KDE,
# no Portage overlay. Only the packages needed for bare-metal hypervisor
# operation are installed.
#
# Runlevel layout:
#   sysinit  → udev, cgroups, modules
#   boot     → localmount, networking
#   default  → vhost-user-gpu, smechvisord
#   shutdown → standard halt/reboot

echo "[smechvisor] Configuring OpenRC runlevels in $SMECH_TARGET..."

for dir in \
    "$SMECH_TARGET/etc/runlevels/sysinit" \
    "$SMECH_TARGET/etc/runlevels/boot" \
    "$SMECH_TARGET/etc/runlevels/default" \
    "$SMECH_TARGET/etc/runlevels/shutdown" \
    "$SMECH_TARGET/etc/init.d" \
    "$SMECH_TARGET/usr/sbin" \
    "$SMECH_TARGET/usr/share/smechvisord/web" \
    "$SMECH_TARGET/var/log/smechvisord" \
    "$SMECH_TARGET/var/lib/smechvisord/vms"; do
    sudo mkdir -p "$dir"
done

# Standard OpenRC sysinit services
for svc in devfs dmesg udev cgroups; do
    sudo ln -sf "/etc/init.d/$svc" "$SMECH_TARGET/etc/runlevels/sysinit/$svc" 2>/dev/null || true
done

# Boot services
for svc in modules localmount hostname networking; do
    sudo ln -sf "/etc/init.d/$svc" "$SMECH_TARGET/etc/runlevels/boot/$svc" 2>/dev/null || true
done

# Default runlevel: GPU daemon first, then control plane
sudo ln -sf "/etc/init.d/vhost-user-gpu" "$SMECH_TARGET/etc/runlevels/default/vhost-user-gpu" 2>/dev/null || true
sudo ln -sf "/etc/init.d/smechvisord"    "$SMECH_TARGET/etc/runlevels/default/smechvisord"    2>/dev/null || true

# Shutdown
for svc in mount-ro savecache killprocs; do
    sudo ln -sf "/etc/init.d/$svc" "$SMECH_TARGET/etc/runlevels/shutdown/$svc" 2>/dev/null || true
done

# ── Install OpenRC init scripts ───────────────────────────────────────────────

echo "[smechvisor] Installing OpenRC init scripts..."
sudo install -m 755 "$SCRIPT_DIR/openrc/smechvisord"    "$SMECH_TARGET/etc/init.d/smechvisord"
sudo install -m 755 "$SCRIPT_DIR/openrc/vhost-user-gpu" "$SMECH_TARGET/etc/init.d/vhost-user-gpu"

# ── Build smechvisord daemon ──────────────────────────────────────────────────

echo "[smechvisor] Building smechvisord daemon (Rust/Axum)..."
cd "$SCRIPT_DIR/daemon"
cargo build --release
sudo install -m 755 target/release/smechvisord "$SMECH_TARGET/usr/sbin/smechvisord"
cd "$SCRIPT_DIR"

# ── Install web assets ────────────────────────────────────────────────────────

echo "[smechvisor] Installing web assets..."
sudo cp -r "$SCRIPT_DIR/web/." "$SMECH_TARGET/usr/share/smechvisord/web/"

# ── kernel modules check ──────────────────────────────────────────────────────
# Remind the operator to ensure KVM and VFIO modules are built into the kernel
# or available as modules in the SmechVisor image.

echo ""
echo "[smechvisor] Build complete."
echo ""
echo "  Ensure the following kernel modules are available in the SmechVisor image:"
echo "    kvm kvm_intel (or kvm_amd) vfio vfio-pci vhost vhost-net"
echo ""
echo "  For PCIe passthrough, add to kernel cmdline:"
echo "    intel_iommu=on iommu=pt   (Intel)"
echo "    amd_iommu=on   iommu=pt   (AMD)"
echo ""
echo "  smechvisord listens on 0.0.0.0:8080 by default."
echo "  Override with: SMECHVISORD_BIND=<addr:port>"
echo "  Web assets:    SMECHVISORD_WEB_DIR=<path>"
