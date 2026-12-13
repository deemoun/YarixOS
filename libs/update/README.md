# Signed YarixOS userspace packages

The host packer accepts a YarixOS ELF executable and a raw 32-byte Ed25519
signing seed stored outside the source tree. The image builder takes the
corresponding public key from `assets/etc/update.pub`. Provision that key
before building media intended to verify packages.

```sh
cargo run -p yarix-update --example pack -- /private/path/seed --public-key assets/etc/update.pub
cargo run -p yarix-update --example pack -- /private/path/seed tool 2 /path/to/tool tool.pkg
```

Both commands require a new output file. In the guest, run
`update verify /data/tool.pkg`. Success prints the signed module name,
numeric version and target architecture. Verification is read-only.

Format version 1 has an 88-byte little-endian header signed with Ed25519,
followed by its 64-byte signature and the ELF. The header carries the magic,
ELF machine type, package ABI, module version, payload length, a zero-padded
32-byte module name, four reserved zero bytes and the payload SHA-256 digest.
The maximum executable size is 16 MiB. The ABI field identifies the userspace
interface expected by the package. The host packer currently targets ABI 1.

## Install, select and recover

`update install /data/tool.pkg` accepts a signed package for a module enabled
in the base image. Use `module-version` on both targets, or `calendar` on
ARM64. Compile the module-version example with `YARIX_MODULE_VERSION=2` to
give the updated executable visible output. The signed numeric version is
supplied independently to the packer. After validation and version checks, both local install and remote apply
require a durable pre-update snapshot of /data before the first store write.
If snapshot creation fails, installation stops. Use `snapshot list` to inspect
the saved generations and `snapshot retain N` to set automatic retention (1–16).
Install publishes the package before
switching the active record. `update status NAME` and `update list` display
the active and previous versions. Zero selects the bundled copy.
`update rollback NAME` swaps the two entries.

Boot ARM with `base-system`, press B in the native UEFI prompt, or hold Shift
during BIOS boot to bypass module resolution. Removing the data disk also
selects the base programs. Native console text appears on supported linear
VBE/GOP framebuffers. Firmware keyboard input at the UEFI prompt is available
before ExitBootServices. The running native shell uses i8042 or serial input.

## ARM64 release downloads

Publish one signed index per module and architecture. For example, pack
`module-version` version 2 into `module-version-2.pkg`. Run the same pack
command with the same inputs, a different output filename and a final
`--index` argument to write only the signed header. Host both files in
the same HTTPS directory, and give the index URL to `update check URL`
or `update apply URL`. The index authenticates the module name, ABI,
target, version, length and digest. Apply compares the downloaded package's
header to the index, verifies the payload and calls the local installer.
