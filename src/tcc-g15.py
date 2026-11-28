# (c) github.com/AlexIII
# GPLv3

import os
import sys
from GUI.AppGUI import runApp, errorExit
# from pyuac import main_requires_admin

def createAppLockFile():
    # works for windows only
    import tempfile
    import os
    basename = (
        os.path.splitext(os.path.abspath(sys.argv[0]))[0]
            .replace("/", "-").replace(":", "").replace("\\", "-")
            + ".lock"
    )
    lockfile = os.path.normpath(tempfile.gettempdir() + "/" + basename)
    if os.path.exists(lockfile):
        os.unlink(lockfile)
    os.open(lockfile, os.O_CREAT | os.O_EXCL | os.O_RDWR)
        

def batteryProbe() -> int:
    """Diagnostic mode: dump the battery snapshot as JSON and exit."""
    import json
    import tempfile
    from dataclasses import asdict
    from Backend.BatteryMonitor import BatteryMonitor

    snapshot = BatteryMonitor().read()
    path = os.environ.get("TCC_G15_BATTERY_OUT")
    if not path:
        try:
            path = os.path.join(tempfile.gettempdir(), "tcc-g15-battery.json")
        except Exception:
            path = os.path.abspath("tcc-g15-battery.json")
    with open(path, "w", encoding="utf-8") as f:
        json.dump(asdict(snapshot), f, indent=2, ensure_ascii=False)
    print(json.dumps(asdict(snapshot), indent=2, ensure_ascii=False))
    print(f"Battery probe written to {path}")
    return 0


# @main_requires_admin
def main():
    if "--battery-probe" in sys.argv:
        return batteryProbe()
    try:
        createAppLockFile()
    except:
        errorExit("程序已在运行 / Another instance of this app is already running")
        return 1
    startMinimized = "--minimized" in sys.argv
    return runApp(startMinimized)

if __name__ == "__main__":
    print("Starting")
    sys.exit(main())
