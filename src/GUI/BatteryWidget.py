from typing import Optional

from PySide6 import QtCore, QtWidgets

from Backend.BatteryMonitor import BatterySnapshot
from GUI.AppColors import Colors
from GUI.i18n import tr


class BatteryWidget(QtWidgets.QFrame):
    """Compact battery status panel.

    Shows charging and discharging power separately so it is obvious whether
    the battery is taking energy in or supplying the system, together with
    battery temperature, state of charge and health.
    """

    _ACCENT_CHARGE = Colors.GREEN.value
    _ACCENT_DISCHARGE = Colors.YELLOW.value
    _ACCENT_IDLE = Colors.GREY.value
    _TEXT_MUTED = '#909090'

    def __init__(self, parent: Optional[QtWidgets.QWidget] = None) -> None:
        super().__init__(parent)
        self.setObjectName('BatteryPanel')
        self.setFrameShape(QtWidgets.QFrame.NoFrame)
        self.setSizePolicy(QtWidgets.QSizePolicy.Policy.Expanding, QtWidgets.QSizePolicy.Policy.Fixed)
        self.setStyleSheet(
            "QFrame#BatteryPanel {"
            "  border: 1px solid #505050;"
            "  border-radius: 4px;"
            "}"
            "QLabel#BatteryCaption {"
            f"  color: {self._TEXT_MUTED};"
            "  font-size: 8px;"
            "  font-weight: 700;"
            "  letter-spacing: 1px;"
            "}"
            "QLabel#BatteryTitle {"
            "  font-size: 9px;"
            "  font-weight: 700;"
            "  letter-spacing: 2px;"
            "}"
            "QLabel#BatteryValue {"
            "  font-size: 16px;"
            "  font-weight: 600;"
            "}"
            "QLabel#BatteryDetail {"
            f"  color: {self._TEXT_MUTED};"
            "  font-size: 8px;"
            "}"
        )

        self._model = QtWidgets.QLabel(tr('Battery', '电池'))
        self._model.setObjectName('BatteryDetail')
        self._model.setToolTip(tr('Installed battery model', '当前电池型号'))

        self._statusDot = QtWidgets.QLabel()
        self._statusDot.setFixedSize(9, 9)
        self._statusDot.setStyleSheet(
            f"background: {self._ACCENT_IDLE}; border: 1px solid #101010; border-radius: 4px;"
        )

        self._percent = QtWidgets.QLabel('--')
        self._percent.setObjectName('BatteryValue')
        self._percent.setAlignment(QtCore.Qt.AlignmentFlag.AlignRight | QtCore.Qt.AlignmentFlag.AlignVCenter)
        self._percent.setToolTip(tr('Battery state of charge', '电池剩余电量'))

        header = QtWidgets.QHBoxLayout()
        header.setContentsMargins(0, 0, 0, 0)
        header.setSpacing(6)
        title = QtWidgets.QLabel(tr('BATTERY', '电池'))
        title.setObjectName('BatteryTitle')
        header.addWidget(title)
        header.addWidget(self._model)
        header.addStretch(1)
        header.addWidget(self._statusDot)
        header.addWidget(self._percent)

        stats = QtWidgets.QHBoxLayout()
        stats.setContentsMargins(0, 3, 0, 0)
        stats.setSpacing(14)
        self._chargeValue = self._makeStat(
            stats, tr('CHARGE', '充电功率'),
            tr('Power flowing into the battery while charging',
               '充电时流入电池的功率')
        )
        self._dischargeValue = self._makeStat(
            stats, tr('DISCHARGE', '放电功率'),
            tr('Power supplied by the battery. While unplugged this is the system power draw.',
               '电池向外输出的功率；拔掉电源时即为整机的电池功耗。')
        )
        self._tempValue = self._makeStat(
            stats, tr('TEMP', '电池温度'),
            tr('Battery cell temperature reported by the Dell EC / DDV interface',
               '由 Dell EC / DDV 接口读取的电池电芯温度')
        )
        self._healthValue = self._makeStat(
            stats, tr('HEALTH', '健康度'),
            tr('Full charge capacity divided by design capacity. 100% means the battery still '
               'holds its design capacity.',
               '满电容量 ÷ 设计容量。100% 表示电池仍能保持出厂设计容量。')
        )

        self._detail = QtWidgets.QLabel(tr('Waiting for battery data...', '正在读取电池数据…'))
        self._detail.setObjectName('BatteryDetail')
        self._detail.setToolTip(tr('Design / full charge capacity, cycle count and battery status',
                                   '设计容量 / 满电容量、循环次数和电池状态'))

        layout = QtWidgets.QVBoxLayout(self)
        layout.setContentsMargins(10, 6, 10, 7)
        layout.setSpacing(3)
        layout.addLayout(header)
        layout.addLayout(stats)
        layout.addWidget(self._detail)

        self.setToolTip(
            tr('Battery information is read from the Dell DDV WMI interface when available, '
               'with the standard Windows battery classes as fallback.',
               '电池信息优先从 Dell DDV WMI 接口读取，不可用时回退到 Windows 标准电池 WMI。')
        )

    def _makeStat(self, parentLayout: QtWidgets.QHBoxLayout, caption: str, tooltip: str) -> QtWidgets.QLabel:
        """Create a caption/value column and append it to *parentLayout*."""
        captionLabel = QtWidgets.QLabel(caption)
        captionLabel.setObjectName('BatteryCaption')
        captionLabel.setToolTip(tooltip)

        valueLabel = QtWidgets.QLabel('--')
        valueLabel.setObjectName('BatteryValue')
        valueLabel.setToolTip(tooltip)

        column = QtWidgets.QVBoxLayout()
        column.setContentsMargins(0, 0, 0, 0)
        column.setSpacing(0)
        column.addWidget(captionLabel)
        column.addWidget(valueLabel)

        parentLayout.addLayout(column, 1)
        return valueLabel

    def _setValue(self, label: QtWidgets.QLabel, text: str, color: Optional[str] = None) -> None:
        label.setText(text)
        if color:
            label.setStyleSheet(f"color: {color};")

    def _setDot(self, color: str) -> None:
        self._statusDot.setStyleSheet(
            f"background: {color}; border: 1px solid #101010; border-radius: 4px;"
        )

    @staticmethod
    def _statusText(status: str) -> str:
        return {
            'Charging': tr('Charging', '充电中'),
            'Discharging': tr('Discharging', '放电中'),
            'Full': tr('Full', '已充满'),
            'AC connected': tr('AC connected', '已接通电源'),
            'On battery': tr('On battery', '电池供电'),
            'Unknown': tr('Unknown', '未知'),
        }.get(status, status)

    def setSnapshot(self, snapshot: BatterySnapshot) -> None:
        if not snapshot.available:
            self._model.setText(snapshot.model or tr('Battery', '电池'))
            self._percent.setText('--')
            self._setDot(self._ACCENT_IDLE)
            for label in (self._chargeValue, self._dischargeValue, self._tempValue, self._healthValue):
                self._setValue(label, '--', self._TEXT_MUTED)
            error = snapshot.error or tr('No battery data available', '暂无电池数据')
            self._detail.setText(tr('No battery data available', '暂无电池数据'))
            self._detail.setToolTip(error)
            return

        self._model.setText(snapshot.model or tr('Battery', '电池'))
        self._model.setToolTip(snapshot.model or tr('Installed battery', '当前电池'))

        percent = snapshot.percent
        self._percent.setText(f'{percent:.0f}%' if percent is not None else '--')

        # Status dot / colour.
        dotColor = self._ACCENT_IDLE
        if snapshot.status == 'Charging':
            dotColor = self._ACCENT_CHARGE
        elif snapshot.status == 'Discharging':
            dotColor = self._ACCENT_DISCHARGE
            if percent is not None and percent <= 15:
                dotColor = Colors.RED.value
        elif snapshot.status in ('Full', 'AC connected'):
            dotColor = self._ACCENT_CHARGE
        self._setDot(dotColor)

        # Charge / discharge power are deliberately shown as two separate
        # values: only one is normally non-zero, and an explicit 0.0 W makes
        # the direction unambiguous.
        if snapshot.charge_power_w is not None:
            self._setValue(self._chargeValue, self._formatPower(snapshot.charge_power_w),
                           self._ACCENT_CHARGE)
        elif snapshot.status == 'Charging':
            self._setValue(self._chargeValue, '--', self._TEXT_MUTED)
        else:
            self._setValue(self._chargeValue, '0.0 W', self._TEXT_MUTED)

        if snapshot.discharge_power_w is not None:
            self._setValue(self._dischargeValue, self._formatPower(snapshot.discharge_power_w),
                           self._ACCENT_DISCHARGE)
        elif snapshot.status == 'Discharging':
            self._setValue(self._dischargeValue, '--', self._TEXT_MUTED)
        else:
            self._setValue(self._dischargeValue, '0.0 W', self._TEXT_MUTED)

        # Temperature.
        if snapshot.temperature_c is not None:
            tempColor = Colors.GREEN.value
            if snapshot.temperature_c >= 45:
                tempColor = Colors.RED.value
            elif snapshot.temperature_c >= 40:
                tempColor = Colors.YELLOW.value
            self._setValue(self._tempValue, f'{snapshot.temperature_c:.1f} °C', tempColor)
        else:
            self._setValue(self._tempValue, '-- °C', self._TEXT_MUTED)

        # Health.
        if snapshot.health_percent is not None:
            healthColor = Colors.GREEN.value
            if snapshot.health_percent < 70:
                healthColor = Colors.RED.value
            elif snapshot.health_percent < 90:
                healthColor = Colors.YELLOW.value
            self._setValue(self._healthValue, f'{snapshot.health_percent:.0f}%', healthColor)
        else:
            self._setValue(self._healthValue, '--', self._TEXT_MUTED)

        details = []
        if snapshot.design_capacity_wh is not None:
            details.append(tr(
                f'Design {snapshot.design_capacity_wh:.1f} Wh',
                f'设计 {snapshot.design_capacity_wh:.1f} Wh',
            ))
        if snapshot.full_capacity_wh is not None:
            details.append(tr(
                f'Full {snapshot.full_capacity_wh:.1f} Wh',
                f'满电 {snapshot.full_capacity_wh:.1f} Wh',
            ))
        if snapshot.cycle_count is not None:
            if snapshot.cycle_count == 1:
                details.append(tr('1 cycle', '1 次循环'))
            else:
                details.append(tr(f'{snapshot.cycle_count} cycles',
                                  f'{snapshot.cycle_count} 次循环'))
        if snapshot.chemistry:
            details.append(snapshot.chemistry)
        if snapshot.manufacture_date:
            details.append(tr(f'Made {snapshot.manufacture_date}',
                              f'生产 {snapshot.manufacture_date}'))
        details.append(self._statusText(snapshot.status))
        if snapshot.voltage_v is not None:
            details.append(f'{snapshot.voltage_v:.2f} V')
        self._detail.setText('   ·   '.join(details))

        tooltipLines = [
            tr(f'Source: {snapshot.source}', f'数据来源：{snapshot.source}'),
            tr(f'Status: {self._statusText(snapshot.status)}',
               f'状态：{self._statusText(snapshot.status)}'),
        ]
        if snapshot.current_a is not None:
            direction = tr('charging', '充电') if snapshot.current_a >= 0 else tr('discharging', '放电')
            tooltipLines.append(tr(
                f'Current: {abs(snapshot.current_a):.2f} A ({direction})',
                f'电流：{abs(snapshot.current_a):.2f} A（{direction}）',
            ))
        if snapshot.model:
            tooltipLines.insert(0, tr(f'Battery: {snapshot.model}',
                                      f'电池：{snapshot.model}'))
        self._detail.setToolTip('\n'.join(tooltipLines))

    @staticmethod
    def _formatPower(watts: float) -> str:
        if watts >= 100:
            return f'{watts:.0f} W'
        return f'{watts:.1f} W'
