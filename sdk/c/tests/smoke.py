"""Build the C examples and exercise them in a fresh QEMU guest."""
import os
from pathlib import Path
import select
import shutil
import subprocess
import tempfile
import time

sdk = Path(__file__).resolve().parents[1]
root = sdk.parents[1]
with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    share = work / "shared"
    share.mkdir()
    for name, source in [("copy", "examples/copy.c"), ("fdtest", "tests/descriptors.c"),
                         ("ls", "examples/ls.c"), ("pathtest", "tests/paths.c"),
                         ("processes", "tests/processes.c"), ("stdio-test", "tests/stdio.c")]:
        subprocess.run([sdk / "cc", sdk / source, "-o", share / name], check=True)
    subprocess.run(["cargo", "build", "--locked", "--release", "--target", "aarch64-unknown-none",
                    "--target-dir", root / "target", "-p", "yarix-c", "--example", "tty-probe"], cwd=root, check=True)
    shutil.copyfile(root / "target/aarch64-unknown-none/release/examples/tty-probe", share / "tty-probe")
    data = bytes(range(256)) * 320 + b"\x00end"
    (share / "input.bin").write_bytes(data)
    names = {f"entry {i:02d}" for i in range(35)} | {"тест"}
    for name in names:
        (share / name).touch()
    expected_shared = {p.name for p in share.iterdir()}
    commands = b"""cp /shared/copy /data/copy
cp /shared/fdtest /data/fdtest
cp /shared/ls /data/ls
cp /shared/pathtest /data/pathtest
cp /shared/processes /data/processes
cd /data
chmod 755 copy fdtest ls pathtest processes
./ls /shared > /data/shared-list
cp /data/shared-list /shared/shared-list
./ls /data > /shared/data-list
./pathtest /data
echo $? > /shared/data-path-status
./pathtest /shared
echo $? > /shared/shared-path-status
./fdtest 2>/shared/stderr
echo $? > /shared/fd-status
./copy /shared/input.bin result.bin
echo $? > /shared/copy-status
./copy result.bin /shared/output.bin
./copy /shared/input.bin result.bin
echo $? > /shared/existing-status
./processes
echo $? > /shared/process-status
cp /shared/tty-probe /data/tty-probe
chmod 755 /data/tty-probe
/data/tty-probe
echo $? > /shared/tty-status
cp /shared/stdio-test /data/test-stdio
chmod 755 /data/test-stdio
/data/test-stdio > /shared/stdio-output
echo $? > /shared/stdio-status
/bin/xxd -l 64 /shared/input.bin > /shared/header.hex
/bin/xxd /shared/input.bin | /bin/xxd -r > /shared/decoded.bin
cat /shared/input.bin | /bin/xxd -p > /shared/plain.hex
NO_COLOR=1 /bin/xxd /shared/input.bin /shared/full.hex
/bin/xxd -r /shared/full.hex /shared/from-file.bin
reboot
"""
    with subprocess.Popen(
        [root / "run.sh", "--tcg", "--headless", "--no-net", "--disk", work / "disk.img",
         "--share", share, "--timeout", "60"],
        cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT
    ) as guest:
        log = bytearray()
        deadline = time.monotonic() + 180
        try:
            def wait_for_boot(start):
                while b"compositor: ready" not in log[start:]:
                    if time.monotonic() > deadline:
                        raise TimeoutError("guest boot timed out")
                    if select.select([guest.stdout], [], [], 1)[0]:
                        chunk = os.read(guest.stdout.fileno(), 8192)
                        if not chunk:
                            raise RuntimeError("guest exited during boot")
                        log.extend(chunk)
            wait_for_boot(0)
            start = len(log)
            guest.stdin.write(commands)
            guest.stdin.flush()
            wait_for_boot(start)
            assert b"reboot requested by pid" in log[start:]
            log.extend(guest.communicate(b"shutdown now\n", timeout=60)[0])
            assert b"power off requested by pid" in log[start:]
            assert (share / "stdio-status").read_text().strip() == "0"
            assert (share / "stdio-output").read_bytes() == b"flushed on return"
            for flags, name in [(["-l","64"],"header.hex"), (["-p"],"plain.hex"), ([],"full.hex")]:
                reference = subprocess.check_output(["xxd", *flags], input=data)
                assert (share / name).read_bytes() == reference, name
            for name in ["decoded.bin", "from-file.bin"]:
                assert (share / name).read_bytes() == data, name
            assert guest.returncode == 0
            for test in ["process", "tty"]:
                status = (share / f"{test}-status").read_text().strip()
                assert status == "0", (test, status)
            for volume in ["data", "shared"]:
                status = (share / f"{volume}-path-status").read_text().strip()
                assert status == "0", (volume, status)
            listed = (share / "shared-list").read_text().splitlines()
            assert sorted(listed) == sorted(expected_shared)
            assert {"copy", "ls", "fdtest", "pathtest", "shared-list"} <= set(
                (share / "data-list").read_text().splitlines()
            )
            assert (share / "fd-status").read_text().strip() == "0"
            assert (share / "stderr").read_bytes() == b"stderr\n"
            assert (share / "copy-status").read_text().strip() == "0"
            assert (share / "existing-status").read_text().strip() == "1"
            assert (share / "output.bin").read_bytes() == data
        except BaseException:
            guest.kill()
            print(log.decode(errors="replace"))
            raise
print("C SDK and xxd host comparison and binary round-trip passed in QEMU")
