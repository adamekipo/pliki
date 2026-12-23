"""Print the project state and the two newest session records as UTF-8."""

import sys
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
MARKER = "<!-- wpisy: najnowsze u góry -->"


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    with (ROOT / "SESSION_HISTORY.md").open(encoding="utf-8-sig") as history:
        if not any(line.strip() == MARKER for line in history):
            raise ValueError("Brak znacznika wpisów w SESSION_HISTORY.md")

        print((ROOT / "PROJECT_STATE.md").read_text(encoding="utf-8-sig").rstrip())
        print("\n# Ostatnie sesje\n")
        count = 0
        for line in history:
            if line.startswith("## "):
                count += 1
                if count > 2:
                    break
            if count:
                print(line, end="")


if __name__ == "__main__":
    main()
