"""Clear Red Gorge through real guest mouse/keyboard input and check its ammo HUD."""
import argparse
import time

from linux_qt import guest_session, screenshot, wait_for
from vibe_strike import DOT, CROSS

DIGITS = [0o75557, 0o26227, 0o71747, 0o71717, 0o55711,
          0o74717, 0o74757, 0o71111, 0o75757, 0o75717]


def check(arch):
    with guest_session(arch, bios=True, memory=768, mouse=True) as (guest, monitor, tmp):
        def event(command):
            monitor.sendall((command + "\n").encode())
            time.sleep(0.045)

        def frame():
            path = tmp / "round.ppm"
            path.unlink(missing_ok=True)
            pixels = screenshot(monitor, path)
            width = int(path.read_bytes().split(b"\n", 2)[1].split()[0])
            return pixels, width

        guest.stdin.write(b"vibestrike; echo exit-$((4+3))\n")
        guest.stdin.flush()
        time.sleep(1.3)
        for key in ("down", "left", "up", "ret"):  # Elimination
            event(f"sendkey {key} 40")
            time.sleep(.08)
        for _ in range(40):
            time.sleep(0.2)
            pixels, width = frame()
            if pixels.count(DOT) == 320 and CROSS in pixels:
                break
        else:
            raise AssertionError("No game HUD")
        event("sendkey f11")
        time.sleep(1)
        pixels,width=frame()
        height=len(pixels)//(width*3)
        center=pixels.index(CROSS)//3
        assert center == width//2 + (height//2-8)*width
        origin=0

        def color(pixels, x, y):
            offset = 3*(origin + x + y*width)
            return pixels[offset:offset+3]

        def ammo():
            pixels, _ = frame()
            values = []
            for x in [width-106, width-58]:
                value = 0
                for dx in [0, 16]:
                    bits = 0
                    for row in range(5):
                        for col in range(3):
                            bits = bits*2 + (color(pixels,x+dx+4*col,height-42+4*row)
                                             in (bytes.fromhex("e4e7dc"), bytes.fromhex("ffc55b")))
                    value = 10*value + DIGITS.index(bits)
                values.append(value)
            return values

        def expect_hud(expected):
            # Input delivery and presentation are asynchronous under TCG.
            deadline = time.monotonic() + 1
            actual = ammo()
            while actual != expected and time.monotonic() < deadline:
                time.sleep(.05)
                actual = ammo()
            assert actual == expected, (expected, actual)

        def click():
            event("mouse_button 1")
            event("mouse_button 0")
            time.sleep(0.2)

        assert ammo() == [8,32]
        # Let an enemy bolt reach the stationary player.
        deadline = time.monotonic()+20
        while time.monotonic()<deadline:
            pixels, _ = frame()
            if color(pixels,110,height-13)==bytes.fromhex("23262b"):
                break
            time.sleep(.25)
        else:
            raise AssertionError("Enemy never damaged player")
        click()
        assert ammo()==[7,32]
        event("sendkey r")
        time.sleep(2)
        assert ammo()==[8,31]
        event("sendkey 2")
        expect_hud([20,80])
        event("mouse_button 1")
        time.sleep(.55)
        event("mouse_button 0")
        remaining, _ = ammo()
        assert 0 < remaining < 19
        event("sendkey r")
        time.sleep(2.8)
        assert ammo()==[20,60+remaining]
        event("sendkey 1")
        expect_hud([8,31])
        deadline=time.monotonic()+100
        while time.monotonic()<deadline:
            pixels,_=frame()
            if pixels.count(DOT)==0:
                break
            # Only fire when the mutant's body is under the fixed crosshair.
            if color(pixels,width//2,height//2)==bytes.fromhex("ffc55b"):
                click()
                if frame()[0].count(DOT) and ammo()[0]==0:
                    event("sendkey r")
                    time.sleep(1.5)
            else:
                time.sleep(.13)
        else:
            raise AssertionError(f"Round ended with {pixels.count(DOT)//64} enemies remaining")
        assert pixels.count(bytes.fromhex("17272c")) > width*height*0.85
        event("sendkey ret")
        time.sleep(.8)
        pixels,_=frame()
        assert pixels.count(DOT)==320 and ammo()==[8,32]
        event("sendkey esc 40")
        time.sleep(.3)
        event("sendkey up 40")
        event("sendkey ret 40")
        wait_for(guest,b"exit-7")
        print(f"{arch}: enemy hit, pistol, automatic rifle, both reloads, five eliminations, restart passed")


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("arch",choices=["aarch64","x86_64"])
    check(parser.parse_args().arch)
