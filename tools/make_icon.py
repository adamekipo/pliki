"""Tworzy assets/pliki.ico (wymaga Pillow). Ikona jest w repozytorium, skrypt służy do zmian."""

from pathlib import Path

from PIL import Image, ImageDraw

S = 1024
img = Image.new("RGBA", (S, S))
d = ImageDraw.Draw(img)
d.rounded_rectangle((32, 32, 992, 992), 210, fill="#2F5BD0")
# Teczka z zakładką i wsuniętą kartką.
d.rounded_rectangle((200, 280, 520, 480), 56, fill="#9DB7F2")
d.rounded_rectangle((200, 350, 824, 700), 56, fill="#9DB7F2")
d.rounded_rectangle((264, 400, 760, 700), 30, fill="#FFFFFF")
d.rounded_rectangle((200, 470, 824, 780), 56, fill="#E9EEF6")
target = Path(__file__).resolve().parent.parent / "assets" / "pliki.ico"
img.resize((256, 256), Image.LANCZOS).save(
    target, sizes=[(n, n) for n in (16, 20, 24, 32, 48, 64, 256)]
)
