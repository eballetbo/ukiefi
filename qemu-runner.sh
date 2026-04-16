#!/usr/bin/env bash
set -euo pipefail
FIRMWARE="$1"
shift

TRANSPORT="${VIRTIO_TRANSPORT:-mmio}"

if [ $# -lt 2 ]; then
    echo "Usage: cargo run [--release] -- <flash.bin> <disk.qcow2>"
    echo ""
    echo "Arguments:"
    echo "  flash.bin      ATF pflash image"
    echo "  disk.qcow2     Disk image with ukiboot partitions"
    echo ""
    echo "Environment:"
    echo "  VIRTIO_TRANSPORT  'mmio' (default) or 'pci'"
    exit 1
fi

FLASH="$1"
DISK="$2"

VIRTIO_ARGS=()
case "$TRANSPORT" in
    pci)
        VIRTIO_ARGS+=(-device "virtio-blk-pci,drive=os,disable-legacy=on,disable-modern=off")
        ;;
    mmio)
        VIRTIO_ARGS+=(-global "virtio-mmio.force-legacy=false")
        VIRTIO_ARGS+=(-device "virtio-blk-device,drive=os")
        ;;
    *)
        echo "Error: VIRTIO_TRANSPORT must be 'mmio' or 'pci', got '$TRANSPORT'" >&2
        exit 1
        ;;
esac

set -x
exec qemu-system-aarch64 \
    -nographic \
    -machine virt,secure=on \
    -cpu cortex-a57 \
    -m 1024 \
    -smp 2 \
    -drive if=pflash,format=raw,unit=0,file="$FLASH" \
    -device loader,file="$FIRMWARE",addr=0x40600000 \
    -drive id=os,file="$DISK",if=none \
    "${VIRTIO_ARGS[@]}"
