# QNX Hypervisor Guest Configuration

Reference configuration for running ukiefi under QNX Hypervisor 7.1.

## Building

```sh
cargo build-qnx
```

## Address Map

All addresses must be consistent across `guest.qvm`,
`src/arch/aarch64/platform/qnx.rs`, and
`aarch64-unknown-none-qnx.ld`.

| Region         | Address                      |
|----------------|------------------------------|
| MMIO           | `0x0000_0000 – 0x3fff_ffff`  |
| PL011 UART     | `0x0900_0000`                |
| virtio-blk     | `0x0a00_0000`                |
| DRAM           | `0x4000_0000 – 0x5fff_ffff`  |
| FDT (from QVM) | placed by hypervisor (in x0) |
| Payload        | `0x4040_0000`                |
| ukiefi code    | `0x4060_0000`                |

## Notes

- **No PCI**: virtio-blk uses MMIO transport (`vdev virtio-blk loc …`),
  not PCI.
- **No PL031 RTC**: the firmware returns `DEVICE_ERROR` from the EFI
  `GetTime()` runtime service.
- **FDT**: QNX Hypervisor generates a device tree matching the VM
  configuration and passes its address in `x0`.
- Adjust `hostdev` and binary paths in `guest.qvm` to match your
  build environment.
