"""Makes the app icon from the logo artwork: assets/litebrisk-llm.png,
assets/litebrisk-llm.ico, and the small copy the app shows in its window,
assets/litebrisk-llm-64.png. Needs Pillow: `python assets/make_icon.py`.

The artwork's rounded square has a rough edge; it is cropped and given a clean one."""
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).parent
# The rounded square in the 2048 px artwork.
LEFT, TOP, SIZE, RADIUS = 235, 235, 1578, 340
# Room around the square, as Windows icons have.
MARGIN = 0.03
OUT = 1024


def draw():
    art = Image.open(HERE / "litebrisk-llm-source.png").convert("RGBA")
    square = art.crop((LEFT, TOP, LEFT + SIZE, TOP + SIZE))
    # The mask is drawn four times larger and scaled down, for a smooth edge; it sits 3 px
    # inside the artwork's edge, which carries a grey fringe.
    big = Image.new("L", (SIZE * 4, SIZE * 4), 0)
    inset = 3 * 4
    ImageDraw.Draw(big).rounded_rectangle(
        (inset, inset, SIZE * 4 - inset, SIZE * 4 - inset), radius=RADIUS * 4, fill=255
    )
    square.putalpha(big.resize((SIZE, SIZE), Image.LANCZOS))
    inner = round(OUT * (1 - 2 * MARGIN))
    icon = Image.new("RGBA", (OUT, OUT), (0, 0, 0, 0))
    offset = (OUT - inner) // 2
    icon.alpha_composite(square.resize((inner, inner), Image.LANCZOS), (offset, offset))
    return icon


def main():
    icon = draw()
    icon.resize((256, 256), Image.LANCZOS).save(HERE / "litebrisk-llm.png", optimize=True)
    icon.resize((64, 64), Image.LANCZOS).save(HERE / "litebrisk-llm-64.png", optimize=True)
    sizes = [(16, 16), (20, 20), (24, 24), (32, 32), (40, 40), (48, 48), (64, 64), (128, 128), (256, 256)]
    icon.save(HERE / "litebrisk-llm.ico", sizes=sizes)


if __name__ == "__main__":
    main()
