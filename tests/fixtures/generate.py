#!/usr/bin/env python3
"""Generates the small, self-made media fixtures in tests/fixtures/media.

All files are synthetic (solid colours, ffmpeg test patterns); they contain no
third-party content and need no licence clearance. Re-running the script must
produce files with the same properties; byte-identical output is not required.

Requirements: Python 3 with Pillow, ffmpeg, libvips (`vips`) with HEIF support.
Run from the repository root: python3 tests/fixtures/generate.py
"""
import pathlib
import subprocess

from PIL import Image

OUT = pathlib.Path(__file__).resolve().parent / "media"
OUT.mkdir(exist_ok=True)


def exif_jpeg(name, size, orientation=None, original=None, offset=None, digitized=None,
              make=None, model=None, lens=None, gps=None):
    im = Image.new("RGB", size, (200, 100, 50))
    # A marker in the top-left corner makes orientation errors visible in renders.
    for x in range(size[0] // 4):
        for y in range(size[1] // 4):
            im.putpixel((x, y), (20, 20, 220))
    exif = Image.Exif()
    if orientation:
        exif[0x0112] = orientation
    if make:
        exif[0x010F] = make
    if model:
        exif[0x0110] = model
    ifd = exif.get_ifd(0x8769)
    if original:
        ifd[0x9003] = original
    if offset:
        ifd[0x9011] = offset
    if digitized:
        ifd[0x9004] = digitized
    if lens:
        ifd[0xA434] = lens
    if gps:
        (lat, lat_ref), (lon, lon_ref) = gps
        g = exif.get_ifd(0x8825)
        g[1], g[2], g[3], g[4] = lat_ref, lat, lon_ref, lon
    im.save(OUT / name, exif=exif.tobytes(), quality=85)


exif_jpeg("exif-full-rot6.jpg", (64, 48), orientation=6, original="2023:07:14 18:30:05",
          offset="+02:00", make="TestMaker", model="TestCam 1", lens="TestLens 50mm",
          gps=(((47.0, 22.0, 36.84), "N"), ((8.0, 32.0, 30.12), "E")))
exif_jpeg("exif-digitized-only.jpg", (40, 30), digitized="2019:12:31 23:59:59")
exif_jpeg("exif-placeholder-date.jpg", (40, 30), original="0000:00:00 00:00:00", orientation=1)
exif_jpeg("exif-south-west.jpg", (40, 30), gps=(((33.0, 52.0, 7.68), "S"), ((151.0, 12.0, 33.48), "W")))
Image.new("RGBA", (30, 20), (0, 128, 0, 255)).save(OUT / "no-exif.png")
(OUT / "not-an-image.jpg").write_bytes(b"this is a text file with a .jpg name\n")
full = (OUT / "exif-full-rot6.jpg").read_bytes()
(OUT / "truncated.jpg").write_bytes(full[: len(full) // 3])
(OUT / "name[shrink=2].jpg").write_bytes((OUT / "exif-digitized-only.jpg").read_bytes())

subprocess.run(["vips", "copy", str(OUT / "exif-full-rot6.jpg"), str(OUT / "photo.avif") + "[Q=40]"], check=True)

plain = OUT / "_plain.mp4"
subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc=size=64x48:rate=10",
                "-f", "lavfi", "-i", "sine=d=1", "-t", "1", "-c:v", "libx264", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-metadata", "creation_time=2022-05-01T10:20:30Z",
                "-metadata", "location=+47.3769+008.5417/", "-y", str(plain)], check=True)
subprocess.run(["ffmpeg", "-v", "error", "-display_rotation", "90", "-i", str(plain), "-c", "copy",
                "-map_metadata", "0", "-y", str(OUT / "video-rot90.mp4")], check=True)
plain.unlink()

# Video format matrix (MED-01.3): one second of test pattern and tone per
# container and codec pair. Container and codec are independent; the names say
# both.
SRC = ["-f", "lavfi", "-i", "testsrc=size=64x48:rate=10", "-f", "lavfi", "-i", "sine=d=1", "-t", "1"]


def video(name, *codec_args):
    subprocess.run(["ffmpeg", "-v", "error", *SRC, *codec_args, "-y", str(OUT / name)], check=True)


video("video-h264.mov", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac",
      "-metadata", "com.apple.quicktime.creationdate=2021-08-14T18:05:00+0200",
      "-movflags", "use_metadata_tags")
video("video-vp9.webm", "-c:v", "libvpx-vp9", "-pix_fmt", "yuv420p", "-b:v", "0", "-crf", "45",
      "-c:a", "libopus", "-metadata", "creation_time=2020-03-02T08:00:00Z")
video("video-hevc.mkv", "-c:v", "libx265", "-x265-params", "log-level=error", "-pix_fmt", "yuv420p",
      "-c:a", "aac")
video("video-mjpeg.avi", "-c:v", "mjpeg", "-q:v", "20", "-c:a", "pcm_s16le", "-ar", "8000")
video("video-h264-10bit.mp4", "-c:v", "libx264", "-pix_fmt", "yuv420p10le", "-c:a", "aac")
h264 = (OUT / "video-h264.mov").read_bytes()
(OUT / "video-truncated.mov").write_bytes(h264[: len(h264) // 3])
print("fixtures written to", OUT)

# Descriptive metadata (LIB-04.1) written by exiftool, a widely used writer, so the
# reader is checked against real XMP and IPTC-IIM output rather than our own bytes.
EXIFTOOL = ["exiftool", "-q", "-overwrite_original"]
Image.new("RGB", (40, 30), (40, 90, 160)).save(OUT / "xmp-iptc.jpg", quality=85)
subprocess.run(EXIFTOOL + [
    "-codedcharacterset=utf8",
    "-XMP-dc:Title=Sunset at the lake", "-XMP-dc:Description=Zürich lakeside in the evening",
    "-XMP-dc:Creator=Test Person", "-XMP-dc:Rights=CC0 1.0",
    "-XMP-dc:Subject=lake", "-XMP-dc:Subject=sunset",
    "-XMP-lr:HierarchicalSubject=Places|Zürich", "-XMP-xmp:Rating=4",
    "-IPTC:ObjectName=IPTC title", "-IPTC:Caption-Abstract=IPTC caption",
    "-IPTC:Keywords=iptc-only", "-IPTC:By-line=IPTC Person",
    str(OUT / "xmp-iptc.jpg")], check=True)
Image.new("RGB", (40, 30), (90, 160, 40)).save(OUT / "iptc-latin1.jpg", quality=85)
subprocess.run(EXIFTOOL + [
    "-charset", "iptc=Latin",
    "-IPTC:Caption-Abstract=Café au lait", "-IPTC:Keywords=Genève", "-IPTC:Keywords=Café",
    "-IPTC:CopyrightNotice=© Test", str(OUT / "iptc-latin1.jpg")], check=True)
Image.new("RGB", (30, 20), (160, 40, 90)).save(OUT / "xmp.png")
subprocess.run(EXIFTOOL + [
    "-XMP-dc:Title=PNG title", "-XMP-dc:Subject=png keyword", "-XMP-xmp:Rating=2",
    str(OUT / "xmp.png")], check=True)
sidecar = OUT / "sidecar.xmp"
sidecar.unlink(missing_ok=True)
subprocess.run(["exiftool", "-q", "-o", str(sidecar),
    "-XMP-dc:Title=Title from the sidecar", "-XMP-dc:Subject=sidecar keyword",
    "-XMP-xmp:Rating=5"], check=True)

# --- format matrix (MED-01.1)
# The same picture as exif-full-rot6.jpg (stored 64x48 with a blue marker top-left,
# EXIF orientation 6, a capture time and a camera) in every other photo format, so
# one set of expectations checks reading, orientation and rendering per format.
def scene(size, shapes, shift=(0, 0)):
    """A picture with a sky gradient and shapes, enough structure for a perceptual hash."""
    from PIL import ImageDraw
    w, h = size
    im = Image.new("RGB", size)
    px = im.load()
    for y in range(h):
        for x in range(w):
            px[x, y] = (60 + 120 * y // h, 110 + 90 * y // h, 200 - 60 * x // w)
    draw = ImageDraw.Draw(im)
    dx, dy = shift
    for kind, box, colour in shapes:
        box = [box[0] * w // 100 + dx, box[1] * h // 100 + dy, box[2] * w // 100 + dx, box[3] * h // 100 + dy]
        (draw.ellipse if kind == "o" else draw.rectangle)(box, fill=colour)
    return im


def similar_set():
    """Similar photos (ADR 0039): one scene, its variants and an unrelated one."""
    from PIL import ImageEnhance
    shapes = [("o", (8, 10, 30, 40), (250, 220, 90)), ("r", (0, 62, 100, 100), (40, 90, 40)),
              ("r", (55, 30, 75, 70), (120, 60, 50)), ("o", (70, 50, 95, 90), (20, 40, 30))]
    base = scene((480, 320), shapes)
    base.save(OUT / "similar-base.jpg", quality=90)
    base.resize((240, 160)).save(OUT / "similar-small.jpg", quality=55)
    ImageEnhance.Brightness(base).enhance(1.08).save(OUT / "similar-bright.jpg", quality=85)
    base.crop((10, 7, 470, 313)).save(OUT / "similar-crop.jpg", quality=85)
    # The next moment of a series: the shapes moved a little (about 1 %).
    scene((480, 320), shapes, shift=(6, 3)).save(OUT / "similar-burst.jpg", quality=90)
    other = [("r", (5, 5, 45, 95), (230, 230, 230)), ("o", (50, 5, 95, 50), (10, 10, 60)),
             ("r", (55, 60, 95, 95), (200, 40, 40))]
    scene((480, 320), other).save(OUT / "similar-other.jpg", quality=90)


def format_matrix():
    base = Image.open(OUT / "exif-full-rot6.jpg")
    exif = base.getexif()
    pixels = base.convert("RGB")
    pixels.save(OUT / "format-rot6.webp", exif=exif.tobytes(), quality=90)
    # Pillow cannot write an EXIF sub-IFD into TIFF; exiftool copies the tags.
    pixels.save(OUT / "format-rot6.tif", compression="tiff_deflate")
    subprocess.run(["exiftool", "-q", "-overwrite_original", "-TagsFromFile", str(OUT / "exif-full-rot6.jpg"),
                    "-all:all", str(OUT / "format-rot6.tif")], check=True)
    # HEIC (HEVC) via libheif; libvips writes the rotation into the file.
    subprocess.run(["vips", "copy", str(OUT / "exif-full-rot6.jpg"), str(OUT / "format-rot6.heic") + "[Q=60]"],
                   check=True)
    # 16 bits per channel, as scanners and raw converters write them.
    wide = OUT / "_wide.v"
    subprocess.run(["vips", "linear", str(OUT / "no-exif.png"), str(wide), "257", "0"], check=True)
    deep = OUT / "_deep.v"
    subprocess.run(["vips", "cast", str(wide), str(deep), "ushort"], check=True)
    subprocess.run(["vips", "copy", str(deep), str(OUT / "format-16bit.tif") + "[compression=deflate]",
                    "--interpretation", "rgb16"], check=True)
    wide.unlink()
    deep.unlink()
    # An animation: the first frame (red) is the one shown.
    frames = [Image.new("RGB", (40, 30), c) for c in [(220, 30, 30), (30, 200, 30), (30, 30, 220)]]
    frames[0].save(OUT / "format-animated.gif", save_all=True, append_images=frames[1:], duration=100, loop=0)


format_matrix()
similar_set()


def motion_fixtures():
    """Live Photo pair and Motion Photo (MED-01.3, ADR 0045).

    `live-photo.jpg` and `live-photo.mov` are the two files of a Live Photo
    (same name, same folder, a short video). `motion-photo.jpg` is a JPEG with
    a short MP4 appended and announced in its XMP (Google Motion Photo 1.0).
    """
    exif_jpeg("live-photo.jpg", (64, 48), original="2024:06:01 12:00:00", offset="+02:00")
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc=size=64x48:rate=10",
                    "-f", "lavfi", "-i", "sine=d=2", "-t", "2", "-c:v", "libx264", "-pix_fmt", "yuv420p",
                    "-c:a", "aac", "-metadata", "com.apple.quicktime.creationdate=2024-06-01T12:00:00+0200",
                    "-movflags", "use_metadata_tags", "-y", str(OUT / "live-photo.mov")], check=True)
    clip = OUT / "_motion.mp4"
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=64x48:rate=10", "-t", "1",
                    "-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-y", str(clip)],
                   check=True)
    video = clip.read_bytes()
    clip.unlink()
    xmp = (
        '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">'
        '<rdf:Description rdf:about="" xmlns:GCamera="http://ns.google.com/photos/1.0/camera/"'
        ' xmlns:Container="http://ns.google.com/photos/1.0/container/"'
        ' xmlns:Item="http://ns.google.com/photos/1.0/container/item/"'
        ' GCamera:MotionPhoto="1" GCamera:MotionPhotoVersion="1" GCamera:MotionPhotoPresentationTimestampUs="0">'
        '<Container:Directory><rdf:Seq>'
        '<rdf:li rdf:parseType="Resource"><Container:Item Item:Mime="image/jpeg" Item:Semantic="Primary"'
        ' Item:Length="0" Item:Padding="0"/></rdf:li>'
        '<rdf:li rdf:parseType="Resource"><Container:Item Item:Mime="video/mp4" Item:Semantic="MotionPhoto"'
        f' Item:Length="{len(video)}"/></rdf:li>'
        '</rdf:Seq></Container:Directory></rdf:Description></rdf:RDF></x:xmpmeta>'
    ).encode()
    exif_jpeg("_still.jpg", (64, 48), original="2024:06:02 09:30:00", offset="+02:00")
    still = (OUT / "_still.jpg").read_bytes()
    (OUT / "_still.jpg").unlink()
    payload = b"http://ns.adobe.com/xap/1.0/\x00" + xmp
    app1 = b"\xff\xe1" + (len(payload) + 2).to_bytes(2, "big") + payload
    (OUT / "motion-photo.jpg").write_bytes(still[:2] + app1 + still[2:] + video)


motion_fixtures()
