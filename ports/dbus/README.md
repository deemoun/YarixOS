# Guest session D-Bus

The graphical session starts one upstream Debian D-Bus 1.14.10 daemon inside YarixOS. Init launches it through the guest Linux ABI without device or management capabilities and waits for its listener before starting desktop clients. An abnormal exit uses the desktop's bounded restart policy. The broker runs with the guest's single Linux user identity. Its configuration is in `/etc/dbus-1/session.conf`.

Linux clients inherit `DBUS_SESSION_BUS_ADDRESS=unix:abstract=yarix-session`. The transport uses guest-local AF_UNIX stream sockets and EXTERNAL authentication. Native QDBus uses a statically linked libdbus 1.16.2 client. Its Unix transport connects to the same abstract socket with the C SDK's `yarix_local_connect`. A native client can use the normal Qt service, object and message APIs. Kernel channels carry bytes, and the upstream broker owns name resolution, dispatch, signals and replies.

## Try it in a guest

From the YarixOS terminal:

```sh
/examples/dbus/qt-dbus-echo &
linuxrun /linux/bin/dbus-send --session --print-reply --dest=org.yarixos.Echo /echo org.yarixos.Echo.Echo string:hello
```

The native Qt service registers `org.yarixos.Echo`. The Linux client prints a method return containing `Qt received: hello`. In Linux Shell, invoke `dbus-send` directly. Use `org.freedesktop.DBus.ListNames` at destination `org.freedesktop.DBus` and path `/` to inspect ownership.

## Build and test

Both normal images contain architecture-specific packages. To regenerate the Linux binaries and runtime libraries, run `python3 ports/dbus/package-debian.py aarch64` or substitute `x86_64`. Package URLs and SHA-256 digests are pinned in `debian.json`. Notices ship under `/licenses/session-bus`.

For native application development, prepare the Qt SDK with `ports/qt/prepare-sdk.sh` using the same architecture and Rust environment as the native Qt port. Fetch the [upstream client source](https://dbus.freedesktop.org/releases/dbus/dbus-1.16.2.tar.xz), SHA-256 `0ba2a1a4b16afe7bceb2c07e9ce99a8c2c3508e5dec290dbb643384bd6beb7e2`. Then run:

```sh
ports/dbus/native/build-qt.sh aarch64 path/to/dbus-1.16.2
ports/dbus/echo/build.sh aarch64
```

Repeat with `x86_64`. The toolchain discovers the resulting libdbus package. Applications can use `find_package(Qt6 REQUIRED COMPONENTS DBus)` and link `Qt6::DBus`. Rebuild both guest images, then run:

```sh
python3 xtask/tests/dbus_guest.py aarch64
python3 xtask/tests/dbus_guest.py x86_64
```

## Desktop services

Guest init starts and supervises `/bin/desktop-services` on the session bus. Linux and native Qt clients use the same names and object paths.

| Interface | Supported operations |
| --- | --- |
| `org.freedesktop.FileManager1` | `ShowItems` reveals each local file in Files. `ShowFolders` opens each local directory. Each URI opens a separate window. |
| `org.freedesktop.portal.OpenURI` | `OpenURI` accepts HTTP and HTTPS, launches the guest opener and sends the caller a request-scoped `Response`. The response reports whether the opener succeeded. Page loading happens separately in Browser. |
| `org.freedesktop.portal.FileChooser` | `OpenFile` and `SaveFile` use a Qt picker with Home, Shared, and the last visited folder. The response carries selected file URIs. |
| `org.freedesktop.Notifications` | Plain-text summaries and bodies, buttons, expiry, replacement and explicit close. `GetCapabilities` reports actions and body support. |

For example, from Linux Shell:

```sh
dbus-send --session --print-reply --dest=org.freedesktop.FileManager1 /org/freedesktop/FileManager1 org.freedesktop.FileManager1.ShowItems array:string:file:///etc/dbus-1/session.conf string:
```

The `--check-fd` client sends an open file after seeking past its first byte. A second native process reads through the Linux broker. The `--check-open-file` client sends a named text document to the portal. The desktop test uses stock Linux dbus-send to reach the native services. A Qt client creates and closes a notification, sends a loopback URL through the portal and checks the request path and response.

The transport supports abstract Unix streams, polling and kernel-supplied peer credentials. The broker accepts one file descriptor per message. Native libdbus and Linux sendmsg/recvmsg pass a duplicate with the first byte. The duplicate shares the file offset. Socket and pipe transfer and multiple descriptors per message are unsupported. The descriptor-based `org.freedesktop.portal.OpenURI.OpenFile` accepts readable, named text documents with txt, md, log, conf, ini, json, csv or xml extensions. It resolves the file to its guest path and uses the desktop opener. It rejects writable and ask requests. This path-based handoff does not grant exclusive access to the original inode. Service activation, filesystem-backed Unix sockets, a system bus and independent user sessions also remain outside the current implementation.

Run the desktop app compatibility checks against both rebuilt guest images with
`python3 xtask/tests/app_compat.py`. The checks exercise the opener, the
session bus and picker, an unmodified Linux Qt window, live appearance
changes, FeatherPad editing and menus, and Gemini Commander file operations.
