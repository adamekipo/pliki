"""Atomically prepend one concise session record to SESSION_HISTORY.md.

Uses only Python's standard library. Run with --help for the required fields.
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import re
import sys
import tempfile
import time
from datetime import datetime
from uuid import uuid4


ROOT = Path(__file__).resolve().parent.parent
HISTORY = ROOT / "SESSION_HISTORY.md"
LOCK = Path(__file__).resolve().parent / ".session-history.lock"
MARKER = "<!-- wpisy: najnowsze u góry -->"


def one_line(value: str) -> str:
    return re.sub(r"\s+", " ", value).strip()


def acquire_lock(handle) -> None:
    if os.name == "nt":
        import msvcrt

        for _ in range(50):
            try:
                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                return
            except OSError:
                time.sleep(0.1)
        raise TimeoutError("Nie udało się uzyskać blokady historii sesji")
    else:
        import fcntl

        fcntl.flock(handle.fileno(), fcntl.LOCK_EX)


def release_lock(handle) -> None:
    if os.name == "nt":
        import msvcrt

        handle.seek(0)
        msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
    else:
        import fcntl

        fcntl.flock(handle.fileno(), fcntl.LOCK_UN)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--agent", required=True, help="Nazwa agenta/modelu lub dostawcy")
    parser.add_argument("--cel", required=True, help="Cel sesji")
    parser.add_argument("--rezultat", required=True, help="Rzeczywisty rezultat")
    parser.add_argument("--zmiany", default="Brak", help="Zmienione pliki lub komponenty")
    parser.add_argument("--weryfikacja", default="Nie dotyczy", help="Wykonane sprawdzenie")
    parser.add_argument("--otwarte", default="Brak", help="Otwarte sprawy i następny krok")
    parser.add_argument("--session-id", default=None, help="Stały identyfikator sesji do bezpiecznego ponowienia")
    args = parser.parse_args()

    session_id = args.session_id or str(uuid4())
    if not re.fullmatch(r"[A-Za-z0-9._:-]{1,120}", session_id):
        parser.error("--session-id może zawierać tylko litery, cyfry, kropkę, _, : i -")

    timestamp = datetime.now().astimezone().strftime("%Y-%m-%d %H:%M %z")
    entry = "\n".join(
        [
            f"## {timestamp} — {one_line(args.agent)}",
            f"<!-- session-id: {session_id} -->",
            f"- Cel: {one_line(args.cel)}",
            f"- Rezultat: {one_line(args.rezultat)}",
            f"- Zmiany: {one_line(args.zmiany)}",
            f"- Weryfikacja: {one_line(args.weryfikacja)}",
            f"- Otwarte / następny krok: {one_line(args.otwarte)}",
        ]
    )

    if not HISTORY.is_file():
        raise FileNotFoundError(HISTORY)

    with LOCK.open("a+b") as lock_handle:
        acquire_lock(lock_handle)
        try:
            current = HISTORY.read_text(encoding="utf-8")
            if MARKER not in current:
                raise ValueError("Brak znacznika wpisów w SESSION_HISTORY.md")
            if f"<!-- session-id: {session_id} -->" in current:
                print(f"Wpis tej sesji już istnieje: {session_id}")
                return 0
            updated = current.replace(MARKER, f"{MARKER}\n\n{entry}", 1)
            descriptor, temporary = tempfile.mkstemp(prefix=".session-history-", suffix=".tmp", dir=ROOT)
            try:
                with os.fdopen(descriptor, "w", encoding="utf-8", newline="\n") as output:
                    output.write(updated)
                os.replace(temporary, HISTORY)
            finally:
                if os.path.exists(temporary):
                    os.unlink(temporary)
            print(f"Zapisano najnowszy wpis sesji: {session_id}")
            return 0
        finally:
            release_lock(lock_handle)


if __name__ == "__main__":
    sys.exit(main())
