"""Minimal English / Simplified Chinese localisation for the UI.

The application is small, so a full gettext catalogue would be overkill.  Use
``tr("English text", "中文文本")`` at the point where a string is displayed.
The selected language is stored in QSettings and can also be forced with
``--lang zh`` / ``--lang en`` on the command line.
"""

import sys
from enum import Enum
from typing import Optional

from PySide6 import QtCore


class Language(Enum):
    English = "en"
    Chinese = "zh"


_current = Language.English


def getLanguage() -> Language:
    return _current


def setLanguage(language: Language) -> None:
    global _current
    _current = language


def isChinese() -> bool:
    return _current is Language.Chinese


def tr(english: str, chinese: str) -> str:
    """Return the Chinese text when Chinese is selected, else the English one."""
    return chinese if _current is Language.Chinese else english


def detectLanguage() -> Language:
    """Use the first Chinese UI language reported by Windows, if any."""
    try:
        locale = QtCore.QLocale.system()
        for name in locale.uiLanguages():
            code = name.lower()
            if code.startswith("zh"):
                return Language.Chinese
            if code.startswith("en"):
                return Language.English
        if locale.language() == QtCore.QLocale.Language.Chinese:
            return Language.Chinese
    except Exception:
        pass
    return Language.English


def _languageFromArgv(argv: list[str]) -> Optional[Language]:
    for index, arg in enumerate(argv):
        value = None
        if arg == "--lang" and index + 1 < len(argv):
            value = argv[index + 1]
        elif arg.startswith("--lang="):
            value = arg.split("=", 1)[1]
        if value is None:
            continue
        value = value.lower()
        if value.startswith("zh"):
            return Language.Chinese
        if value.startswith("en"):
            return Language.English
    return None


def initLanguage(settings: Optional[QtCore.QSettings] = None,
                 argv: Optional[list[str]] = None) -> Language:
    """Resolve language: command line > saved setting > Windows UI language."""
    language = _languageFromArgv(argv if argv is not None else sys.argv)
    if language is None and settings is not None:
        saved = settings.value("app/language")
        if saved in (Language.Chinese.value, Language.English.value):
            language = Language(saved)
    if language is None:
        language = detectLanguage()
    setLanguage(language)
    return language
