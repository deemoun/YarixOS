"""Run packaged Git, Directory Navigator and Midnight Commander in a fresh, offline guest."""

import argparse
import json
import time

from linux_qt import guest_session, root, wait_for


def exercise(arch, https, image):
    folder = root / "target/workbench" / arch
    metrics = {"arch": arch, "git_version_ms": []}
    with guest_session(arch, shared=None if image else folder, memory=768) as (guest, _, _):

        def send(data):
            guest.stdin.write(data)
            guest.stdin.flush()

        def command(line, want=b"", code=0):
            start = time.monotonic()
            send((line + "; echo rc-$?-done-$((5+8))\n").encode())
            result = wait_for(guest, b"done-13")
            ms = round(1000 * (time.monotonic() - start))
            print(line, ms, flush=True)
            if f"rc-{code}-done-13".encode() not in result or want not in result:
                raise RuntimeError(result[-1300:])
            return ms

        command("cd /data")
        if image:
            command("dn --version", b"Directory Navigator 1.1.21")
            command("ypkg run dn --version", b"Directory Navigator 1.1.21")
            command("git --version", b"git version 2.39.5")
            command("mc --version", b"Midnight Commander 4.8.29")
            command("git", b"usage: git", 1)
            command("ypkg list", b"system command")
            for name in ("git", "mc", "dn", "bash"):
                command("command -v " + name, ("/bin/" + name).encode())
                command("ypkg info " + name, b"installed")
                command("ypkg remove " + name)
                command(name + " --version", b"not installed", 1)
                command("ypkg rollback")
                command("ypkg info " + name, b"installed")
                command("ypkg remove " + name)
                command("ypkg install " + name)
                command("ypkg verify " + name)
            command("ypkg run git --version", b"git version 2.39.5")
            command("bash --version", b"GNU bash, version 5.2.15")
            command("bash -c 'items=(one two); echo ${items[1]}-$(pwd) | cat'", b"two-/data")
            command("bash -c 'exit 23'", code=23)
            command("mkdir -p /data/home && echo 'export BASH_RC_TEST=started' >/data/home/.bashrc")
            send(b"bash\n")
            wait_for(guest, b"bash-5.2")
            send(b'echo "$BASH_RC_TEST-$BASH_VERSION"\n')
            wait_for(guest, b"started-5.2.15", b"bash-5.2")
            send(b"echo check-123\x7f4\n")
            wait_for(guest, b"check-124", b"bash-5.2")
            send(b"sleep 30\n")
            wait_for(guest, b"sleep 30", b"\x1b[?2004l")
            time.sleep(0.3)
            send(b"\x1a")
            wait_for(guest, b"Stopped", b"bash-5.2")
            send(b"jobs\n")
            wait_for(guest, b"Stopped", b"sleep 30", b"bash-5.2")
            send(b"bg\n")
            wait_for(guest, b"sleep 30 &", b"bash-5.2")
            send(b"fg\n")
            wait_for(guest, b"sleep 30")
            time.sleep(0.25)
            send(b"\x03")
            wait_for(guest, b"bash-5.2")
            send(b"cat\n")
            wait_for(guest, b"cat", b"\x1b[?2004l")
            time.sleep(0.25)
            send(b"\x03")
            wait_for(guest, b"bash-5.2")
            send(b"echo alive-$BASH_VERSION\n")
            wait_for(guest, b"alive-5.2.15", b"bash-5.2")
            send(b"exit\n")
            wait_for(guest, b"yarix:/data$ ")
            command("rm /data/home/.bashrc")
        else:
            for tier in ["core", "https"] if https else ["core"]:
                command(f"cp /shared/{tier}.tar pkg.tar")
                command("linuxrun /linux/bin/busybox tar -xf pkg.tar")
                command("rm pkg.tar")
                metrics[tier + "_bytes"] = (folder / (tier + ".tar")).stat().st_size
            command("chmod 755 workbench/bin/* workbench/libexec/*")
        command("mkdir repo && cd repo")
        git = "git " if image else "/data/workbench/bin/git "
        for _ in range(5):
            metrics["git_version_ms"].append(
                command(git + "--version", b"git version 2.39.5")
            )
        command(git + "init -q -b main")
        command(git + "config user.name Test")
        command(git + "config user.email test@example.org")
        command("echo hello >test")
        command(git + "add test")
        command(git + "commit -m initial", b"root-commit")
        command(git + "log --oneline", b"initial")
        metrics["clone_ms"] = command(git + "clone /data/repo /data/clone")
        command("cat /data/clone/test", b"hello")
        command(git + "init --bare -q -b main /data/remote")
        command("echo changed >test")
        command(git + "commit -am second")
        metrics["push_ms"] = command(git + "push /data/remote main")
        metrics["pull_ms"] = command(
            git + "-C /data/clone pull --ff-only /data/remote main"
        )
        command("cat /data/clone/test", b"changed")
        command(git + "-C /data/clone status", b"working tree clean")
        if https:
            # No NIC. Check loader and transport failure propagation only.
            command(
                git + "ls-remote https://127.0.0.1:1/repo", b"Failed to connect", 128
            )
        if image:
            send(b"mc; echo rc-$?-done-$((5+8))\n")
            wait_for(guest, b"Quit", b"| test ", b"Edit")
            send(b"\x1b[21~")
            wait_for(guest, b"rc-0-done-13")
        command("mkdir /data/inbox && mkdir /data/outbox && cd /data/inbox")
        command("echo viewer-check >test")
        if image:
            start = time.monotonic()
            send(b"dn; echo rc-$?-done-$((5+8))\n")
            wait_for(guest, b"Welcome to Directory Navigator", b"F10")
            metrics["dn_panel_ms"] = round(1000 * (time.monotonic() - start))
            # Close the help overlay and the first-run dialog before navigating.
            send(b"\x1b")
            time.sleep(0.5)
            send(b"\x1b")
            time.sleep(0.5)
            send(b"\x1b[B")
            time.sleep(0.25)
            send(b"\x1bOR")
            wait_for(guest, b"viewer-check")
            send(b"\x1b")
            time.sleep(0.5)
            send(b"\x1b[21~")
            wait_for(guest, b"rc-0-done-13")
        start = time.monotonic()
        mc = b"mc" if image else b"/data/workbench/bin/mc"
        send(mc + b" /data/inbox /data/outbox; echo rc-$?-done-$((5+8))\n")
        wait_for(guest, b"Quit", b"| test ", b"Edit")
        metrics["mc_panel_ms"] = round(1000 * (time.monotonic() - start))
        # Switch panels twice, select the file, view it, then copy it using F5.
        send(b"\t\t\x1bOB\x1bOR")
        wait_for(guest, b"viewer-check", b"/data/inbox/test")
        send(b"q")
        wait_for(guest, b"GNU Midnight Commander 4.8.29")
        send(b"\x1b[15~")
        wait_for(guest, b" Copy ")
        send(b"\r")
        # Wait for MC to restore the command cursor after copying. An early
        # F10 cancels the transfer. Both consoles have 28 rows.
        wait_for(guest, b"\x1b[27;3H")
        send(b"\x1b[21~")
        wait_for(guest, b"rc-0-done-13")
        command("cat /data/outbox/test", b"viewer-check")
    print(metrics)
    if image:
        return
    (folder / "measurements.json").write_text(json.dumps(metrics, indent=2) + "\n")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("arch", choices=["aarch64", "x86_64"])
    mode = p.add_mutually_exclusive_group()
    mode.add_argument("--https", action="store_true")
    mode.add_argument("--image", action="store_true")
    args = p.parse_args()
    exercise(args.arch, args.https, args.image)
