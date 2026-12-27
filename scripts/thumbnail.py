"""Three deterministic, locally rendered documentary covers. No network or model."""
import base64
import binascii
from pathlib import Path
import subprocess
import textwrap
import uuid

from produce_episode import ProductionError

WIDTH, HEIGHT = 3840, 2160
MAX_JPEG = 2 * 1024 * 1024
LABELS = ("Title-led", "Question-led", "Story-led")


def ffmpeg(args, directory):
    result = subprocess.run(["ffmpeg", "-nostdin", "-hide_banner", "-loglevel", "error",
                             "-y", *args], cwd=directory, capture_output=True, timeout=60)
    if result.returncode:
        raise ProductionError("Thumbnail render failed: " + result.stderr.decode("utf-8", "replace")[-500:])


def clean(value):
    if not isinstance(value, str):
        raise ProductionError("Thumbnail text must be text")
    value = " ".join(value.split())
    if not value or len(value) > 120 or any(ord(c) < 32 for c in value):
        raise ProductionError("Thumbnail text needs 1–120 characters")
    return value


def concepts(plan, custom=None):
    defaults = [plan["title"], plan["hook"], plan["scenes"][0]["heading"]]
    if custom is None:
        return [clean(x) for x in defaults]
    if not isinstance(custom, list) or len(custom) != 3:
        raise ProductionError("Supply exactly three thumbnail text fields")
    return [clean(x) if isinstance(x, str) and x.strip() else clean(defaults[i])
            for i, x in enumerate(custom)]


def import_art(path, data):
    if data.get("authorized") is not True:
        raise ProductionError("Confirm rights to the artwork before importing")
    raw = data.get("jpeg", "")
    if not isinstance(raw, str) or len(raw) > 950000:
        raise ProductionError("Artwork exceeds the local import limit")
    try:
        binary = base64.b64decode(raw, validate=True)
    except (ValueError, binascii.Error) as exc:
        raise ProductionError("Invalid JPEG artwork") from exc
    if not binary.startswith(b"\xff\xd8") or not binary.endswith(b"\xff\xd9"):
        raise ProductionError("Import JPEG artwork")
    src = path / ".art-input.jpg"
    out = path / ".art-normalized.jpg"
    try:
        src.write_bytes(binary)
        ffmpeg(["-f","mjpeg","-i",src.name,"-vf",
                "scale=1920:1080:force_original_aspect_ratio=decrease",
                "-frames:v","1","-threads","1","-q:v","3",out.name], path)
        if not out.is_file() or not out.stat().st_size:
            raise ProductionError("Invalid JPEG artwork")
        out.replace(path / "thumbnail-art.jpg")
    finally:
        src.unlink(missing_ok=True)
        out.unlink(missing_ok=True)


def draw_text(directory, name, value, width, x, y, color="white", size=210, center=False):
    # Use a textfile with expansion disabled. No text can become filter syntax.
    value = clean(value)
    cols = max(10, int(width / (size * .68)))
    lines = textwrap.wrap(value, width=cols, break_long_words=True, break_on_hyphens=False)
    if len(lines) > 4:
        cols = max(cols, (len(value)+3)//4+3)
        lines = textwrap.wrap(value, width=cols, break_long_words=True, break_on_hyphens=False)
    size = min(size, int(width / (max(len(line) for line in lines) * .80)), 950 // max(1,len(lines)))
    (directory / (name+".txt")).write_text("\n".join(lines), encoding="utf-8")
    font = Path("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf")
    selector = f"fontfile={font}" if font.is_file() else "font=Sans"
    return (f"drawtext={selector}:textfile={name}.txt:expansion=none:"
            f"fontsize={size}:fontcolor={color}:line_spacing={size//6}:x={x}:y={y}")


def render_set(path, plan, custom=None):
    words = concepts(plan, custom)
    version = str(uuid.uuid4())
    root = path / "thumbnails"
    root.mkdir(exist_ok=True)
    directory = root / version
    directory.mkdir()
    art = path / "thumbnail-art.jpg"
    has_art = art.is_file()
    # Different typography/compositions, not three near-identical color swaps.
    palettes = [("0x101C29", "0xF5C86B"), ("0x172B2B", "0x9AE5CA"), ("0x241B31","0xECBDFF")]
    for i, (bg, accent) in enumerate(palettes):
        out = directory / f"thumbnail-{i+1}.jpg"
        base = ["-f","lavfi","-i",f"color=c={bg}:s={WIDTH}x{HEIGHT}:r=1"]
        filters = []
        if has_art:
            # Cover crop in a defined picture region. Original artwork remains untouched.
            base += ["-i",str(art.resolve())]
            if i == 0:
                w,h,x,y = 1760,2160,2080,0
            elif i == 1:
                w,h,x,y = 3840,1030,0,0
            else:
                w,h,x,y = 1400,1680,160,240
            overlay = (f"[1:v]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},setsar=1[art];"
                       f"[0:v][art]overlay={x}:{y}[base]")
            input_label = "[base]"
        else:
            overlay = ""
            input_label = "[0:v]"
        if i == 0:
            filters += [f"drawbox=x=0:y=0:w=40:h=2160:color={accent}:t=fill",
                        f"drawbox=x=190:y=240:w=350:h=24:color={accent}:t=fill"]
            if not has_art:
                filters += [f"drawbox=x=3490:y=0:w=350:h=2160:color={accent}@0.15:t=fill",
                            f"drawbox=x=3230:y=1530:w=610:h=630:color={accent}@0.19:t=fill"]
            filters.append(draw_text(directory,"main",words[i],1770 if has_art else 3050,"190","(h-th)/2",size=250 if has_art else 355))
        elif i == 1:
            if has_art:
                filters += [f"drawbox=x=0:y=1030:w=3840:h=28:color={accent}:t=fill",
                            draw_text(directory,"main",words[i],3400,"(w-tw)/2","1110+(950-th)/2",size=245)]
            else:
                filters += [f"drawbox=x=0:y=0:w=3840:h=410:color={accent}@0.12:t=fill",
                            draw_text(directory,"context",plan["title"],3400,"(w-tw)/2","95",color=accent,size=110),
                            draw_text(directory,"main",words[i],3400,"(w-tw)/2","410+(1600-th)/2",size=350)]
        else:
            x = 1740 if has_art else 290
            w = 1910 if has_art else 3260
            filters += [f"drawbox=x={x}:y=290:w=210:h=20:color={accent}:t=fill",
                        draw_text(directory,"main",words[i],w,str(x),"380+(1150-th)/2",size=250 if has_art else 335),
                        f"drawbox=x={x}:y=1510:w={w}:h=12:color={accent}@0.7:t=fill",
                        draw_text(directory,"context",plan["title"],w,str(x),"1580",color=accent,size=105)]
        graph = overlay + (";" if overlay else "") + input_label + ",".join(filters) + "[out]"
        # Bounded JPEG size; repeat only if the artwork is unusually detailed.
        for quality in (3, 6, 10, 15, 23):
            ffmpeg([*base,"-filter_complex_threads","1","-filter_complex",graph,
                    "-map","[out]","-frames:v","1","-threads","1","-q:v",str(quality),out.name],directory)
            if out.stat().st_size <= MAX_JPEG:
                break
        else:
            raise ProductionError("Thumbnail exceeds 2 MiB after compression")
        print(f"Rendered thumbnail {i+1}/3",flush=True)
    return {"version":version,"items":[{"slot":i+1,"label":LABELS[i],"text":words[i]}
                                        for i in range(3)],"selected":None,
            "artwork":has_art}


def select(path, state, slot, version):
    current = state.get("thumbnail_set")
    if not current or current["version"] != version or type(slot) is not int or slot not in (1,2,3):
        raise ProductionError("Review the current thumbnail set first")
    file = path / "thumbnails" / version / f"thumbnail-{slot}.jpg"
    if not file.is_file():
        raise ProductionError("Thumbnail image is missing")
    current["selected"] = slot
