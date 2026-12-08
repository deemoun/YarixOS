"""Regenerate the unsigned QA fixtures with the Android SDK, clang, and Rust's LLD."""
import os
from pathlib import Path
import subprocess
import tempfile
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile, ZipInfo

out = Path(__file__).resolve().parent
tools = Path(os.environ["ANDROID_BUILD_TOOLS"])
android = Path(os.environ["ANDROID_JAR"])
lld = next(Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()).glob("lib/rustlib/*/bin/rust-lld"))
with tempfile.TemporaryDirectory() as temp:
    work = Path(temp)
    def run(*args):
        subprocess.run(args, check=True, cwd=work)
    (work / "Main.java").write_text("package dev.yarix.qa; public class Main extends android.app.Activity {}")
    run("javac", "--release", "8", "-cp", android, "-d", ".", "Main.java")
    run(tools / "d8", "--min-api", "23", "--lib", android, "dev/yarix/qa/Main.class")
    for version in (1, 2):
        permission = '<uses-permission android:name="android.permission.INTERNET"/>' if version == 2 else ""
        exported = 'android:exported="true"' if version == 2 else ""
        (work / "AndroidManifest.xml").write_text(f'''<manifest xmlns:android="http://schemas.android.com/apk/res/android"
            package="dev.yarix.qa" android:versionCode="{version}" android:versionName="{version}.0">
            <uses-sdk android:minSdkVersion="23" android:targetSdkVersion="28"/>
            {permission}<application><activity android:name=".Main" {exported}/></application></manifest>''')
        run(tools / "aapt2", "link", "-I", android, "--manifest", "AndroidManifest.xml", "-o", "base.apk")
        (work / "sample.c").write_text(f"int fixture_version(void) {{ return {version}; }}")
        run("clang", "--target=aarch64-linux-android23", "-fPIC", "-c", "sample.c", "-o", "sample.o")
        run(lld, "-flavor", "gnu", "-shared", "-s", "-soname", "libsample.so", "sample.o", "-o", "libsample.so")
        with ZipFile(work / "base.apk") as base:
            entries = {name: base.read(name) for name in base.namelist()}
        entries.update({"classes.dex": (work/"classes.dex").read_bytes(), "lib/arm64-v8a/libsample.so": (work/"libsample.so").read_bytes()})
        for repack in ([False, True] if version == 1 else [False]):
            filename = f"qa-{version}" + ("-repacked" if repack else "") + ".apk"
            with ZipFile(out / filename, "w") as apk:
                for name in sorted(entries, reverse=repack):
                    info = ZipInfo(name, (2021 if repack else 2020, 1, 1, 0, 0, 0))
                    apk.writestr(info, entries[name], ZIP_STORED if repack else ZIP_DEFLATED)

    (work / "Flow.java").write_text("""class Flow {
        static int check(String s, int i) {
            try {
                switch (i) {
                    case 1: return s.length();
                    case 2: return 20;
                    case 3: return 30;
                    case 4: return 40;
                    default: return -1;
                }
            } catch (NullPointerException e) { return -2; }
        }
    }""")
    run("javac", "--release", "8", "Flow.java")
    run(tools / "d8", "--min-api", "23", "Flow.class")
    with ZipFile(out / "qa-1.apk") as old, ZipFile(out / "flow.apk", "w") as apk:
        for name, data in [("AndroidManifest.xml", old.read("AndroidManifest.xml")),
                           ("classes.dex", (work / "classes.dex").read_bytes())]:
            apk.writestr(ZipInfo(name), data, ZIP_DEFLATED)
