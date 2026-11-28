"""Battery status, power, temperature and health reader for Dell G15 laptops.

The data is collected from two independent Windows interfaces:

* Dell DDV WMI (``root\\wmi:DDVWmiMethodFunction``) - available on many Dell
  notebooks made after ~2020.  It exposes battery temperature, current,
  voltage, design/full capacity, cycle count and chemistry.  Accessing the
  interface requires administrator privileges, which this app already needs.
* The standard ACPI battery WMI classes (``root\\wmi:BatteryStatus``,
  ``BatteryStaticData``, ``BatteryFullChargedCapacity``, ...).  These work on
  every Windows laptop and provide charge/discharge rate directly.

The DDV interface is used when available, with the standard classes filling
in the gaps (and acting as a complete fallback when DDV is not present or the
app is not running elevated).
"""

from dataclasses import dataclass
from datetime import datetime
import time
from typing import Any, Optional

try:
    from wmi import WMI  # type: ignore
except Exception:  # pragma: no cover - only happens on non-Windows systems
    WMI = None  # type: ignore


@dataclass
class BatterySnapshot:
    available: bool = False
    source: str = ""
    status: str = "Unknown"
    percent: Optional[float] = None
    charge_power_w: Optional[float] = None
    discharge_power_w: Optional[float] = None
    temperature_c: Optional[float] = None
    voltage_v: Optional[float] = None
    current_a: Optional[float] = None
    design_capacity_wh: Optional[float] = None
    full_capacity_wh: Optional[float] = None
    health_percent: Optional[float] = None
    cycle_count: Optional[int] = None
    chemistry: Optional[str] = None
    manufacture_date: Optional[str] = None
    model: Optional[str] = None
    error: Optional[str] = None


def _as_int(value: Any) -> Optional[int]:
    try:
        if value is None:
            return None
        return int(value)
    except (TypeError, ValueError):
        return None


def _as_float(value: Any) -> Optional[float]:
    try:
        if value is None:
            return None
        return float(value)
    except (TypeError, ValueError):
        return None


def _valid_temperature(raw: Optional[int]) -> Optional[float]:
    """Convert the ACPI battery temperature unit (0.1 K) to Celsius."""
    if raw is None or raw <= 0 or raw >= 0xFFFF:
        return None
    celsius = raw / 10.0 - 273.15
    # Reject clearly bogus values (e.g. a sensor returning 0 or 0xFFFF).
    if not (-20.0 <= celsius <= 90.0):
        return None
    return round(celsius, 1)


def _signed_16(value: Optional[int]) -> Optional[int]:
    """Interpret the low 16 bits of an ACPI integer as a signed value."""
    if value is None:
        return None
    value &= 0xFFFF
    if value >= 0x8000:
        value -= 0x10000
    return value


def _decode_battery_date(raw: Optional[int]) -> Optional[str]:
    """Decode the DDV/ACPI packed manufacture date (day, month, year-1980)."""
    if raw is None:
        return None
    day = raw & 0x1F
    month = (raw >> 5) & 0x0F
    year = ((raw >> 9) & 0x7F) + 1980
    if not (1 <= day <= 31 and 1 <= month <= 12 and 1980 <= year <= 2100):
        return None
    try:
        return datetime(year, month, day).strftime("%Y-%m-%d")
    except ValueError:
        return None


_CHEMISTRY_NAMES = {
    1: "Other",
    2: "Unknown",
    3: "Lead Acid",
    4: "NiCd",
    5: "NiMH",
    6: "Li-ion",
    7: "Li-Po",
    8: "Zinc Air",
    9: "Li-ion",  # Some drivers use 9 for lithium ion as well
}

_CHEMISTRY_ALIASES = {
    "Li-I": "Li-ion",
    "LiP": "Li-Po",
    "LION": "Li-ion",
    "LIPO": "Li-Po",
}


class _DellDdvBattery:
    """Reader for the Dell DDV WMI battery interface (requires admin)."""

    NAME = "Dell DDV"

    def __init__(self) -> None:
        if WMI is None:
            raise RuntimeError("wmi module is not available")
        self._wmi = WMI(namespace="root\\WMI")
        self._obj = self._wmi.DDVWmiMethodFunction()[0]
        self._index = self._find_battery_index()

    def _raw_call(self, method: str, index: int) -> Optional[int]:
        try:
            func = getattr(self._obj, method)
            result = func(index)
        except Exception:
            return None
        if isinstance(result, (tuple, list)):
            if not result:
                return None
            result = result[0]
        value = _as_int(result)
        if value is None or value == -1 or value == 0xFFFFFFFF:
            return None
        return value

    def _find_battery_index(self) -> int:
        # The first battery is index 1 according to the DDV interface docs.
        for index in (1, 0):
            raw = self._raw_call("BatteryVoltage", index)
            if raw is not None and 5000 <= (raw & 0xFFFF) <= 25000:
                return index
        return 1

    def _call(self, method: str) -> Optional[int]:
        return self._raw_call(method, self._index)

    def _call_str(self, method: str) -> Optional[str]:
        try:
            func = getattr(self._obj, method)
            result = func(self._index)
        except Exception:
            return None
        if isinstance(result, (tuple, list)):
            if not result:
                return None
            result = result[0]
        if isinstance(result, bytes):
            result = result.decode("ascii", "ignore")
        if not isinstance(result, str):
            return None
        result = result.strip("\x00 ").strip()
        return result or None

    def read_static(self) -> dict[str, Any]:
        design_mah = self._call("BatteryDesignCapacity")
        full_mah = self._call("BatteryFullChargeCapacity")
        design_mv = self._call("BatteryDesignVoltage")
        full_mah = full_mah & 0xFFFF if full_mah is not None else None
        design_mah = design_mah & 0xFFFF if design_mah is not None else None
        design_mv = design_mv & 0xFFFF if design_mv is not None else None

        # DDV capacities are in mAh; convert to Wh with the design voltage.
        design_wh = full_wh = None
        if design_mah and design_mv and 5000 <= design_mv <= 25000:
            design_wh = design_mah * design_mv / 1_000_000.0
            if full_mah:
                full_wh = full_mah * design_mv / 1_000_000.0

        cycle = self._call("BatteryCycleCount")
        if cycle is not None:
            cycle &= 0xFFFF
            if cycle == 0xFFFF:
                cycle = None

        chemistry = self._call_str("BatteryChemistryValue")
        if chemistry:
            chemistry = _CHEMISTRY_ALIASES.get(chemistry, chemistry)

        return {
            "design_capacity_wh": design_wh,
            "full_capacity_wh": full_wh,
            "design_capacity_mah": design_mah,
            "full_capacity_mah": full_mah,
            "design_voltage_v": design_mv / 1000.0 if design_mv else None,
            "cycle_count": cycle,
            "chemistry": chemistry,
            "manufacture_date": _decode_battery_date(self._call("BatteryManufactureDate")),
            "manufacturer": self._call_str("BatteryManufactureName"),
        }

    def read_dynamic(self) -> dict[str, Any]:
        voltage_raw = self._call("BatteryVoltage")
        current_raw = self._call("BatteryCurrent")
        temp_raw = self._call("BatteryTemperature")
        soc_raw = self._call("BatteryRelativeStateOfCharge")

        voltage_v = None
        if voltage_raw is not None:
            mv = voltage_raw & 0xFFFF
            if 5000 <= mv <= 25000:
                voltage_v = mv / 1000.0

        current_a = None
        if current_raw is not None:
            ma = _signed_16(current_raw)
            if ma is not None and -30000 <= ma <= 30000:
                current_a = ma / 1000.0

        percent = None
        if soc_raw is not None:
            soc = soc_raw & 0xFFFF
            if 0 <= soc <= 100:
                percent = float(soc)

        return {
            "voltage_v": voltage_v,
            "current_a": current_a,
            "temperature_c": _valid_temperature(temp_raw),
            "percent": percent,
        }


class _WindowsWmiBattery:
    """Reader for the standard Windows ACPI battery WMI classes."""

    NAME = "Windows WMI"

    def __init__(self) -> None:
        if WMI is None:
            raise RuntimeError("wmi module is not available")
        self._wmi = WMI(namespace="root\\WMI")
        self._cim = None
        self._static: dict[str, Any] = {}
        self._static_loaded = False

    def _first(self, wmi_class: Any) -> Optional[Any]:
        try:
            instances = wmi_class()
            return instances[0] if instances else None
        except Exception:
            return None

    def _load_static(self) -> dict[str, Any]:
        if self._static_loaded:
            return self._static
        self._static_loaded = True

        static = self._first(self._wmi.BatteryStaticData)
        full = self._first(self._wmi.BatteryFullChargedCapacity)
        cycles = self._first(self._wmi.BatteryCycleCount)

        design_wh = _as_float(getattr(static, "DesignedCapacity", None)) if static else None
        full_wh = _as_float(getattr(full, "FullChargedCapacity", None)) if full else None
        # The standard ACPI battery classes report these values in mWh.
        if design_wh is not None:
            design_wh = design_wh / 1000.0 if design_wh > 0 else None
        if full_wh is not None:
            full_wh = full_wh / 1000.0 if full_wh > 0 else None

        cycle_count = _as_int(getattr(cycles, "CycleCount", None)) if cycles else None
        if cycle_count is not None and cycle_count == 0xFFFF:
            cycle_count = None

        chemistry_code = _as_int(getattr(static, "Chemistry", None)) if static else None
        chemistry = _CHEMISTRY_NAMES.get(chemistry_code) if chemistry_code else None

        model = None
        if static is not None:
            model = getattr(static, "DeviceName", None)
        cim = self._get_cim()
        if cim is not None:
            battery = self._first(cim.Win32_Battery)
            if battery is not None:
                if not model:
                    model = getattr(battery, "Name", None)
                if design_wh is None:
                    design_wh = _as_float(getattr(battery, "DesignCapacity", None))
                    if design_wh is not None and design_wh > 0:
                        design_wh = design_wh / 1000.0
                if full_wh is None:
                    full_wh = _as_float(getattr(battery, "FullChargeCapacity", None))
                    if full_wh is not None and full_wh > 0:
                        full_wh = full_wh / 1000.0
                if chemistry is None:
                    chemistry_code = _as_int(getattr(battery, "Chemistry", None))
                    chemistry = _CHEMISTRY_NAMES.get(chemistry_code) if chemistry_code else None

        if chemistry == "Unknown":
            chemistry = None

        self._static = {
            "design_capacity_wh": design_wh,
            "full_capacity_wh": full_wh,
            "cycle_count": cycle_count,
            "chemistry": chemistry,
            "manufacture_date": _decode_battery_date(
                _as_int(getattr(static, "ManufactureDate", None)) if static else None
            ),
            "model": model,
        }
        return self._static

    def _get_cim(self) -> Any:
        if self._cim is None:
            try:
                self._cim = WMI()
            except Exception:
                self._cim = False  # type: ignore
        return self._cim or None

    def read_static(self) -> dict[str, Any]:
        try:
            return dict(self._load_static())
        except Exception:
            return {}

    def read_dynamic(self) -> dict[str, Any]:
        status = self._first(self._wmi.BatteryStatus)
        if status is None:
            return {}

        data: dict[str, Any] = {
            "power_online": bool(getattr(status, "PowerOnline", False)),
            "charging": bool(getattr(status, "Charging", False)),
            "discharging": bool(getattr(status, "Discharging", False)),
        }

        charge_rate = _as_float(getattr(status, "ChargeRate", None))
        discharge_rate = _as_float(getattr(status, "DischargeRate", None))
        if charge_rate is not None and charge_rate > 0:
            data["charge_power_w"] = charge_rate / 1000.0
        if discharge_rate is not None and discharge_rate > 0:
            data["discharge_power_w"] = discharge_rate / 1000.0

        voltage = _as_float(getattr(status, "Voltage", None))
        if voltage is not None and 5000 <= voltage <= 25000:
            data["voltage_v"] = voltage / 1000.0

        remaining = _as_float(getattr(status, "RemainingCapacity", None))
        if remaining is not None and remaining > 0:
            data["remaining_capacity_wh"] = remaining / 1000.0

        # Battery temperature is not always exposed through the standard
        # ACPI class, but some BIOSes do provide it.
        temp = self._first(self._wmi.BatteryTemperature)
        if temp is not None:
            data["temperature_c"] = _valid_temperature(
                _as_int(getattr(temp, "Temperature", None))
            )
        return data


class BatteryMonitor:
    """Combines the Dell DDV and standard Windows battery interfaces."""

    REFRESH_STATIC_SEC = 60.0

    def __init__(self) -> None:
        self._std: Optional[_WindowsWmiBattery] = None
        self._ddv: Optional[_DellDdvBattery] = None
        self._std_static: dict[str, Any] = {}
        self._ddv_static: dict[str, Any] = {}
        self._static_ts = 0.0
        self._last_error: Optional[str] = None

        try:
            self._std = _WindowsWmiBattery()
        except Exception as ex:
            self._last_error = f"Windows battery WMI unavailable: {ex}"

        try:
            self._ddv = _DellDdvBattery()
        except Exception as ex:
            # This is expected on non-Dell laptops and when not elevated.
            print(f"BatteryMonitor: Dell DDV unavailable: {ex}")

    @property
    def _source(self) -> str:
        if self._ddv is not None:
            return _DellDdvBattery.NAME
        if self._std is not None:
            return _WindowsWmiBattery.NAME
        return "Unavailable"

    def _refresh_static(self, now: float) -> None:
        if now - self._static_ts < self.REFRESH_STATIC_SEC:
            return
        self._static_ts = now
        if self._std is not None:
            try:
                self._std_static = self._std.read_static()
            except Exception:
                self._std_static = {}
        if self._ddv is not None:
            try:
                self._ddv_static = self._ddv.read_static()
            except Exception:
                self._ddv_static = {}

    def read(self) -> BatterySnapshot:
        """Return a snapshot; never raises so the UI timer stays alive."""
        snapshot = BatterySnapshot(source=self._source)
        try:
            self._read_into(snapshot)
        except Exception as ex:
            snapshot.error = str(ex)
            self._last_error = str(ex)
        if snapshot.source and snapshot.source != "Unavailable":
            snapshot.available = any(
                value is not None
                for value in (
                    snapshot.percent,
                    snapshot.charge_power_w,
                    snapshot.discharge_power_w,
                    snapshot.temperature_c,
                    snapshot.health_percent,
                )
            )
        if not snapshot.available and self._last_error:
            snapshot.error = snapshot.error or self._last_error
        return snapshot

    def _read_into(self, snapshot: BatterySnapshot) -> None:
        now = time.time()
        self._refresh_static(now)

        std_dyn: dict[str, Any] = {}
        ddv_dyn: dict[str, Any] = {}

        if self._std is not None:
            try:
                std_dyn = self._std.read_dynamic()
            except Exception:
                std_dyn = {}
        if self._ddv is not None:
            try:
                ddv_dyn = self._ddv.read_dynamic()
            except Exception:
                ddv_dyn = {}

        ddv_has_data = any(value is not None for value in ddv_dyn.values())
        if ddv_has_data and std_dyn:
            snapshot.source = "Dell DDV + Windows WMI"
        elif ddv_has_data:
            snapshot.source = "Dell DDV"
        elif std_dyn:
            snapshot.source = "Windows WMI"
        else:
            snapshot.source = "Unavailable"

        # Static data: standard WMI reports mWh directly and is the most
        # reliable source; DDV (mAh) fills in when the standard class is
        # missing a value.
        static = dict(self._std_static)
        for key in ("design_capacity_wh", "full_capacity_wh", "cycle_count",
                    "chemistry", "manufacture_date", "model"):
            if static.get(key) is None and self._ddv_static.get(key) is not None:
                static[key] = self._ddv_static[key]

        design_wh = static.get("design_capacity_wh")
        full_wh = static.get("full_capacity_wh")

        # DDV capacities are a useful fallback when the standard WMI class
        # does not report them (or reports zero).
        if design_wh is None and self._ddv_static.get("design_capacity_wh"):
            design_wh = self._ddv_static["design_capacity_wh"]
        if full_wh is None and self._ddv_static.get("full_capacity_wh"):
            full_wh = self._ddv_static["full_capacity_wh"]

        snapshot.design_capacity_wh = round(design_wh, 1) if design_wh else None
        snapshot.full_capacity_wh = round(full_wh, 1) if full_wh else None
        if design_wh and full_wh and design_wh > 0:
            health = full_wh / design_wh * 100.0
            if 0 < health <= 150:
                snapshot.health_percent = round(health, 1)
        snapshot.cycle_count = static.get("cycle_count")
        snapshot.chemistry = static.get("chemistry")
        snapshot.manufacture_date = static.get("manufacture_date")
        snapshot.model = static.get("model")

        # Dynamic data.
        if std_dyn:
            snapshot.percent = std_dyn.get("percent")
            snapshot.voltage_v = std_dyn.get("voltage_v")
            snapshot.charge_power_w = std_dyn.get("charge_power_w")
            snapshot.discharge_power_w = std_dyn.get("discharge_power_w")
            snapshot.temperature_c = std_dyn.get("temperature_c")
        if ddv_dyn:
            if ddv_dyn.get("percent") is not None:
                snapshot.percent = ddv_dyn["percent"]
            if ddv_dyn.get("voltage_v") is not None:
                snapshot.voltage_v = ddv_dyn["voltage_v"]
            if ddv_dyn.get("temperature_c") is not None:
                snapshot.temperature_c = ddv_dyn["temperature_c"]
            if ddv_dyn.get("current_a") is not None:
                snapshot.current_a = ddv_dyn["current_a"]

        # Standard BatteryStatus does not always expose the full capacity, so
        # compute the percentage from the remaining capacity when needed.
        remaining_wh = std_dyn.get("remaining_capacity_wh")
        if snapshot.percent is None and remaining_wh is not None and full_wh:
            snapshot.percent = max(0.0, min(100.0, remaining_wh / full_wh * 100.0))

        power_online = bool(std_dyn.get("power_online", False))
        discharging = bool(std_dyn.get("discharging", False))
        charging = bool(std_dyn.get("charging", False))

        # Some BIOSes report "AC connected" but do not set the Charging flag.
        if snapshot.charge_power_w is not None and not discharging:
            charging = True
        if snapshot.discharge_power_w is not None and not charging:
            discharging = True

        # Compute power from DDV current when the standard charge/discharge
        # rates are not available, or when they are zero but current flows.
        if (snapshot.charge_power_w is None and snapshot.discharge_power_w is None
                and snapshot.current_a is not None and snapshot.voltage_v is not None):
            power = snapshot.current_a * snapshot.voltage_v
            if power < 0:
                snapshot.discharge_power_w = round(abs(power), 2)
                discharging = True
            elif power > 0:
                snapshot.charge_power_w = round(power, 2)
                charging = True
            if not std_dyn:
                power_online = charging or power_online

        # Match the values to the actual power state so a positive DDV current
        # can never be shown as charging while the battery is discharging.
        if discharging:
            if snapshot.discharge_power_w is None and snapshot.charge_power_w is not None:
                snapshot.discharge_power_w = abs(snapshot.charge_power_w)
            snapshot.charge_power_w = None
        elif charging:
            if snapshot.charge_power_w is None and snapshot.discharge_power_w is not None:
                snapshot.charge_power_w = abs(snapshot.discharge_power_w)
            snapshot.discharge_power_w = None

        # Remove invalid/zero power values so the UI can distinguish "0 W"
        # from "not reported".
        if snapshot.charge_power_w is not None:
            snapshot.charge_power_w = round(snapshot.charge_power_w, 2)
            if snapshot.charge_power_w <= 0:
                snapshot.charge_power_w = None
        if snapshot.discharge_power_w is not None:
            snapshot.discharge_power_w = round(snapshot.discharge_power_w, 2)
            if snapshot.discharge_power_w <= 0:
                snapshot.discharge_power_w = None

        # Status string.
        if charging:
            snapshot.status = "Charging"
        elif power_online:
            if snapshot.percent is not None and snapshot.percent >= 99.5:
                snapshot.status = "Full"
            else:
                snapshot.status = "AC connected"
        elif discharging:
            snapshot.status = "Discharging"
        elif snapshot.percent is not None:
            snapshot.status = "On battery"
        else:
            snapshot.status = "Unknown"

        if snapshot.percent is not None and snapshot.percent > 100:
            snapshot.percent = 100.0
