"""Verify the original English Word 6 UI on the default ARM64 debug desktop."""
from pathlib import Path
import shutil
import tempfile
import time

from linux_qt import guest_session, root, screenshot, wait_for
from w16_word import prepare


def document_round_trip(folder, disk):
    """Interrupt Word after Ctrl+S and compare both lines after a cold boot."""
    def seed(target):
        shutil.copyfile(disk, target)

    for reopen in (False, True):
        with guest_session("aarch64", profile="debug", shared=folder, mouse=True,
                           seed=seed if reopen else None) as (guest, monitor, work):
            guest.stdin.write(b"w16run --probe /shared/WINWORD.EXE &\r")
            guest.stdin.flush()
            wait_for(guest, b"w16run: window shown")
            time.sleep(1)
            x, y = 640, 400

            def click(tx, ty):
                nonlocal x, y
                while (x, y) != (tx, ty):
                    dx = max(-60, min(60, tx - x))
                    dy = max(-60, min(60, ty - y))
                    monitor.sendall(f"mouse_move {dx} {dy}\n".encode())
                    x, y = x + dx, y + dy
                    time.sleep(.06)
                monitor.sendall(b"mouse_button 1\n")
                time.sleep(.1)
                monitor.sendall(b"mouse_button 0\n")
                time.sleep(.3)

            def keys(*names):
                for name in names:
                    monitor.sendall(f"sendkey {name} 60\n".encode())
                    time.sleep(.35)

            def lines():
                path = work / "document.ppm"
                path.unlink(missing_ok=True)
                rgb = screenshot(monitor, path)
                # Ignore the selection background and the caret below the text.
                return [tuple(rgb[(row * 1280 + col) * 3] < 130
                              for row in range(top, top + 11) for col in range(344, 390))
                        for top in (214, 227)]

            keys("ret")
            if reopen:
                keys("alt-f")
                click(348, 157)
                keys(*"yarix", "ret")
                time.sleep(1)
                assert lines() == expected, "Ctrl+S document changed after forced stop"
                keys("alt-f4")
                wait_for(guest, b"probe finished, code 0")
            else:
                click(440, 240)
                keys(*"hello", "ctrl-s", *"yarix", "ret")
                time.sleep(.6)
                keys("ret", *"word")
                expected = lines()
                assert all(sum(line) > 25 for line in expected)
                keys("ctrl-s")
                # No WM_CLOSE, shutdown or post-exit disk flush. A later
                # unsaved edit must not leak into the recovered document.
                keys("x")
                time.sleep(1)
                assert lines() != expected, "post-save edit was not processed"
                monitor.sendall(b"stop\n")
                time.sleep(.3)
                shutil.copyfile(work / "data.img", disk)
    print("Word 6 Ctrl+S survived a forced stop and cold boot")


def run():
    media = next((root / "Shared").glob("Microsoft Word 6.0*"), None)
    if media is None:
        raise SystemExit("Place your Word 6 disk images under Shared/Microsoft Word 6.0")
    with tempfile.TemporaryDirectory() as folder:
        prepare(media, Path(folder))
        with guest_session("aarch64", profile="debug", shared=Path(folder), mouse=True) as session:
            guest, monitor, work = session
            guest.stdin.write(b"w16run --probe /shared/WINWORD.EXE &\r")
            guest.stdin.flush()
            wait_for(guest, b"w16run: window shown")

            def keys(*names):
                for key in names:
                    monitor.sendall(f"sendkey {key} 60\n".encode())
                    time.sleep(.3)
                time.sleep(.8)

            def capture(name):
                path = work / (name + ".ppm")
                rgb = screenshot(monitor, path)
                width, height = map(int, path.read_bytes().split(b"\n", 3)[1].split())
                assert (width, height) == (1280, 800), "expected default desktop geometry"
                return rgb

            # Compare ink in the first two lines, excluding the gutter and status bar.
            def ink(rgb, top):
                return sum(rgb[(y * 1280 + x) * 3] < 160
                           for y in range(top, top + 12) for x in range(344, 470))

            time.sleep(1)
            keys("ret")
            blank = capture("blank")
            # Move from the center to the document using relative mouse reports.
            for _ in range(4):
                monitor.sendall(b"mouse_move -50 -40\n")
                time.sleep(.06)
            monitor.sendall(b"mouse_button 1\n")
            time.sleep(.1)
            monitor.sendall(b"mouse_button 0\n")
            keys("h", "e", "l", "l", "o", "ret", "w", "o", "r", "d")
            typed = capture("typed")
            for y in (214, 227):
                assert ink(typed, y) > ink(blank, y) + 25, f"no visible text near row {y}"
            # Crossing the ruler into the toolbar enters a nested guest
            # message loop. A click must interrupt hover tracking promptly.
            def pixels(rgb, left, top, right, bottom):
                return b"".join(rgb[(row * 1280 + left) * 3:(row * 1280 + right) * 3]
                                for row in range(top, bottom))

            def borders(rgb):
                return pixels(rgb, 325, 185, 800, 205)

            def move(direction):
                for dx, dy in [(60, -54), (60, -19)] + [(60, 0)] * 6 + [(10, 0)]:
                    monitor.sendall(f"mouse_move {direction * dx} {direction * dy}\n".encode())
                    time.sleep(.04)

            move(1)
            for toggle in range(4):
                monitor.sendall(b"mouse_button 1\n")
                time.sleep(.06)
                monitor.sendall(b"mouse_button 0\n")
                start = time.monotonic()
                for attempt in range(12):
                    frame = capture(f"toolbar-{toggle}-{attempt}")
                    changed = sum(a != b for a, b in zip(borders(typed), borders(frame)))
                    if (changed > 5000) == (toggle % 2 == 0):
                        break
                    time.sleep(.04)
                else:
                    raise AssertionError("Borders toolbar did not repaint")
                assert time.monotonic() - start < 2, "toolbar hover blocked input"
                time.sleep(.3)
                frame = capture(f"labels-{toggle}")
                for rect in [(850, 130, 880, 145), (451, 160, 510, 174), (330, 160, 380, 174)]:
                    assert pixels(frame, *rect) == pixels(typed, *rect), "toolbar text changed"
            move(-1)
            print("Word 6 repeated Borders toggles and toolbar labels passed")
            # Cross a viewport boundary with distinct numbered lines. Verify
            # the copied top rows as well as the newly exposed ones in pixels.
            for i in range(60):
                for key in ("ret", *f"{i:02}"):
                    monitor.sendall(f"sendkey {key} 35\n".encode())
                    time.sleep(.11)
            time.sleep(1)
            keys("ctrl-home")
            def rows(name):
                rgb = capture(name)
                return [ink(rgb, 214 + 13 * i) for i in range(25)]

            first = rows("home")
            keys("pgdn")
            second = rows("next")
            assert min(second) > 8 and second != first, (first, second)
            keys("pgup")
            assert rows("back") == first, "Page Up did not restore the document"
            print("Word 6 Page Down and Page Up passed")
            keys("alt-f4")
            # Choose No in Word's own save prompt. No changes to the source media.
            for dx, dy in [(55, 45), (55, 45), (53, 46)]:
                monitor.sendall(f"mouse_move {dx} {dy}\n".encode())
                time.sleep(.06)
            monitor.sendall(b"mouse_button 1\n")
            time.sleep(.1)
            monitor.sendall(b"mouse_button 0\n")
            wait_for(guest, b"probe finished, code 0")
            print("Word 6 guest startup, multiline rendering and exit passed")
        with tempfile.TemporaryDirectory() as storage:
            document_round_trip(Path(folder), Path(storage) / "word.img")


if __name__ == "__main__":
    run()
