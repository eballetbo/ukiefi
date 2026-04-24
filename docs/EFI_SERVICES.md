# EFI Services & Protocol Support

`ukiefi` implements a minimal "Just Enough EFI" environment. Its primary goal is to provide enough infrastructure to satisfy `ukiboot` and the Linux kernel, without the complexity of a full UEFI implementation.

## 1. Boot Services

Boot services are available until the OS calls `ExitBootServices()`.

| Category | Service | Status | Description |
| :--- | :--- | :--- | :--- |
| **Memory** | `AllocatePages` | **Implemented** | Page-aligned allocations from RAM. |
| | `FreePages` | **Implemented** | Returns pages to the allocator. |
| | `GetMemoryMap` | **Implemented** | Provides the current memory map to the OS/Bootloader. |
| | `AllocatePool` | **Implemented** | Heap-style small allocations. |
| | `FreePool` | **Implemented** | |
| | `CopyMem` | **Implemented** | Raw memory copy. |
| | `SetMem` | **Implemented** | Raw memory fill. |
| **Protocol** | `HandleProtocol` | **Implemented** | Standard EFI protocol discovery (delegates to `OpenProtocol`). |
| | `OpenProtocol` | **Implemented** | Core protocol dispatch for BlockIO, SimpleFileSystem, DevicePath, LoadedImage, PartitionInfo. |
| | `CloseProtocol` | **Stub** | Returns `SUCCESS` (no reference counting). |
| | `LocateHandle` | **Implemented** | Discovers handles by GUID (BlockIO, PartitionInfo). |
| | `LocateHandleBuffer` | **Implemented** | Same as `LocateHandle` but allocates the buffer. |
| | `LocateProtocol` | **Implemented** | Returns `NOT_FOUND` (no protocol database). |
| **Image** | `LoadImage` | **Implemented*** | Custom PE loader with **UKI Interception** (see below). |
| | `StartImage` | **Implemented** | Transfers execution to the loaded binary. |
| | `Exit` | **Implemented** | Returns from a started image. |
| | `UnloadImage` | **Stub** | Returns `SUCCESS`. |
| | `ExitBootServices` | **Implemented** | Returns `SUCCESS` (no teardown needed). |
| **Misc** | `Stall` | **Implemented** | Minimal delay loop. |
| | `CalculateCrc32` | **Implemented** | Software CRC-32 computation. |
| | `InstallConfigTable` | **Implemented** | Used to pass ACPI RSDP or FDT to the OS. |
| | `SetWatchdogTimer` | **Stub** | Returns `SUCCESS`. |
| **Event** | `CreateEvent` | **Stub** | Returns `SUCCESS` (no timer infrastructure). |
| | `SetTimer` | **Stub** | |
| | `WaitForEvent` | **Stub** | |
| | `SignalEvent` | **Stub** | |
| | `CloseEvent` | **Stub** | |
| | `CheckEvent` | **Stub** | |
| **TPL** | `RaiseTpl` / `RestoreTpl` | **Stub** | Single-threaded firmware; no preemption. |

> [!NOTE]
> **UKI Interception:** The `LoadImage` service detects **Unified Kernel Images (UKI)**. If a UKI is detected, `ukiefi` bails out of the standard PE loader and boots the Linux kernel natively for maximum performance.

## 2. Runtime Services

Runtime services remain available after the OS has taken control of the hardware.

| Service | Status | Description |
| :--- | :--- | :--- |
| `GetTime` | **Implemented** | Proxies to the hardware RTC (PL031). |
| `SetVirtualAddressMap` | **Implemented** | Critical for transitioning UEFI services to OS virtual memory. |
| `GetVariable` | **Feature-gated** | Implemented if `efi-var` feature is enabled. |
| `SetVariable` | **Feature-gated** | Implemented if `efi-var` feature is enabled. |
| `QueryVariableInfo` | **Implemented** | Returns zero capacity. |
| `GetNextVariableName` | **Stub** | Returns `NOT_FOUND`. |
| `ResetSystem` | **Stub** | Ignored (kernel should use PSCI). |
| `SetTime` | **Stub** | Returns `DEVICE_ERROR`. |
| `GetWakeupTime` / `SetWakeupTime` | **Stub** | Returns `UNSUPPORTED`. |
| `UpdateCapsule` / `QueryCapsuleCapabilities` | **Stub** | Returns `UNSUPPORTED`. |

> [!NOTE]
> After `SetVirtualAddressMap`, most runtime services are remapped to a single `not_available` stub that returns `UNSUPPORTED`, since the OS handles time, variables, and reset through its own drivers.

## 3. Supported Protocols

These protocols are registered on handles and satisfy the EFI bootloader requirements:

* **`BlockIoProtocol`**: Read/write sector access to block devices (Virtio-PCI, USDHC/eMMC).
* **`SimpleFileSystemProtocol`**: FAT12/FAT16/FAT32 file-level access.
* **`DevicePathProtocol`**: Binary identification and path resolution.
* **`LoadedImageProtocol`**: Information regarding the memory footprint of the current image.
* **`PartitionInfoProtocol`**: GUID Partition Table (GPT) metadata.
* **`SimpleTextOutputProtocol`**: Console output (routes to PL011 serial).
* **`SimpleTextInputProtocol`**: Console input (stub, returns `NOT_READY`).
