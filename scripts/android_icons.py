"""Make the Android app icon and launch screen pictures (Vault: 75 - Mobile).

From the Khaos logo itself (assets/khaos-k.ico, its 256 px picture: the K with the eye patch on
KHAOS blue #1C4FFD), the same picture as the desktop app:
- an adaptive icon (Android 8+): blue background + the logo with its K inside the safe middle
  (the logo's own blue is the background blue, so its square edge does not show); also the
  Android 12+ launch screen icon
- a themed (monochrome) icon: the K's white as the shape, the eye patch and outline as holes
- a rounded square icon for older phones, and the logo tile for their launch screen

Run from the repo:  python scripts/android_icons.py   (needs Pillow)
Writes crates/km_mobile/res/.
"""
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
RES = ROOT / "crates" / "km_mobile" / "res"
LOGO = ROOT / "assets" / "khaos-k.ico"
DENSITIES = {"mdpi": 1.0, "hdpi": 1.5, "xhdpi": 2.0, "xxhdpi": 3.0, "xxxhdpi": 4.0}
# the K fills 85% of the logo square; in the 108 dp adaptive layer it gets ~49 dp, so even its
# corners stay inside the 66 dp circle every launcher mask keeps
LOGO_DP = 58


def logo() -> Image.Image:
    ico = Image.open(LOGO)
    ico.size = max(ico.info["sizes"])
    return ico.convert("RGBA")


def rounded(img: Image.Image, share: float = 0.2) -> Image.Image:
    """`img` with its corners cut round (drawn 4x big, so the edge is smooth)."""
    w, h = img.size
    mask = Image.new("L", (w * 4, h * 4), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, w * 4 - 1, h * 4 - 1], radius=int(w * 4 * share), fill=255)
    out = img.copy()
    out.putalpha(ImageChops.multiply(img.getchannel("A"), mask.resize((w, h), Image.LANCZOS)))
    return out


def mono(img: Image.Image) -> Image.Image:
    """White where the K is white, clear elsewhere: Android tints it for themed icons."""
    r, g, b, _ = img.split()
    low = ImageChops.darker(ImageChops.darker(r, g), b)  # blue and black are low, white is high
    alpha = low.point(lambda v: max(0, min(255, (v - 70) * 255 // 150)))
    out = Image.new("RGBA", img.size, (255, 255, 255, 0))
    out.putalpha(alpha)
    return out


def layer(img: Image.Image, k: float) -> Image.Image:
    """`img` in the middle of a 108 dp adaptive icon layer at density `k`."""
    side = round(108 * k)
    s = round(LOGO_DP * k)
    out = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    out.alpha_composite(img.resize((s, s), Image.LANCZOS), ((side - s) // 2, (side - s) // 2))
    return out


def main() -> None:
    src = logo()
    shape = mono(src)
    for name, k in DENSITIES.items():
        mip = RES / f"mipmap-{name}"
        mip.mkdir(parents=True, exist_ok=True)
        layer(src, k).save(mip / "ic_launcher_foreground.png")
        layer(shape, k).save(mip / "ic_launcher_monochrome.png")
        s = round(48 * k)
        rounded(src).resize((s, s), Image.LANCZOS).save(mip / "ic_launcher.png")
    # launch screen of Android 11 and older: the logo tile in the middle of the dark window
    draw = RES / "drawable-xxhdpi"
    draw.mkdir(parents=True, exist_ok=True)
    rounded(src).resize((252, 252), Image.LANCZOS).save(draw / "splash_logo.png")
    print("wrote", RES)


if __name__ == "__main__":
    main()
