#!/usr/bin/env bash
set -euo pipefail
set -x
FIRMWARE="$1"
shift

if [ $# -lt 2 ]; then
    echo "Usage: cargo run [--release] -- <flash.bin> <disk.qcow2>"
    echo ""
    echo "Arguments:"
    echo "  flash.bin      ATF pflash image"
    echo "  disk.qcow2     Disk image with ukiboot partitions"
    exit 1
fi

FLASH="$1"
DISK="$2"

exec qemu-system-aarch64 \
    -nographic \
    -machine virt,secure=on \
    -cpu cortex-a57 \
    -m 1024 \
    -smp 2 \
    -drive if=pflash,format=raw,unit=0,file="$FLASH" \
    -device loader,file="$FIRMWARE",addr=0x40600000 \
    -drive id=os,file="$DISK",if=none \
    -device virtio-blk-pci,drive=os,disable-legacy=on,disable-modern=off \
