"""Dependency-free, narration-aware visual rhythm for the local documentary producer."""
from dataclasses import dataclass
import textwrap


@dataclass(frozen=True)
class Beat:
    start: int
    end: int
    layout: int
    focus: str
    absolute_start: int


def validate_rhythm(beat=3, loop=20):
    if type(beat) is not int or type(loop) is not int or not 2 <= beat <= 8 or not 12 <= loop <= 60 or loop < beat * 2:
        raise ValueError("Visual beat must be 2–8s, loop 12–60s and at least two beats long")


def rhythm_windows(offset, duration, beat=3, loop=20):
    """Partition the scene at global loop/beat boundaries, never reset at cuts.

    At 3/20 the loop starts at 0,20,40... and the within-loop changes at
    0,3,...18,20; no extra 21-second change immediately after the 20s cut.
    """
    validate_rhythm(beat, loop)
    if type(offset) is not int or type(duration) is not int or offset < 0 or duration < 1:
        raise ValueError("Use nonnegative whole-second offset and positive duration")
    pos, stop = offset, offset + duration
    while pos < stop:
        cycle, within = divmod(pos, loop)
        step = within // beat
        end = min(stop, cycle * loop + min((step + 1) * beat, loop))
        yield Beat(pos-offset, end-offset, cycle%3, ("heading", "takeaway", "popup")[step%3], pos)
        pos = end


def popup_text(scene, cues, raw_seconds, seconds, window):
    """Use a complete current spoken cue or the author's exact takeaway.

    Never invent a fact, truncate a quote, or change the narration clock.
    """
    if raw_seconds <= 0 or seconds <= 0:
        raise ValueError("Audio and scene lengths must be positive")
    instant = (window.start + window.end) / 2 * raw_seconds / seconds
    for cue in cues:
        if cue["start"] <= instant < cue["end"]:
            text = " ".join(cue["text"].split())
            if 12 <= len(text) <= 92:
                return text
            break
    return scene["takeaway"]


def rhythm_filters(scene, index, total, directory, offset, seconds, raw_seconds, cues, beat=3, loop=20):
    """Build a time-gated FFmpeg filter script for 720p original graphic views.

    Rasterize the graphic at 1fps first, then duplicate to output FPS. This
    is a cut/popup treatment, not per-frame camera animation; all text stays
    above the lower caption band of the existing landscape editor.
    """
    windows = list(rhythm_windows(offset, seconds, beat, loop))
    accent = "0xF0B35E" if index % 2 == 0 else "0x70C9B4"
    filters = []
    def file(name, content, width):
        (directory / f"{name}.txt").write_text(textwrap.fill(content, width), encoding="utf-8")
        return name + ".txt"
    def enable(expr):
        return f":enable='{expr}'" if expr else ""
    def box(x,y,w,h,color,thickness="fill",expr=""):
        filters.append(f"drawbox=x={x}:y={y}:w={w}:h={h}:color={color}:t={thickness}{enable(expr)}")
    def text(name, content, width, size, x, y, color="white", expr=""):
        path=file(name,content,width)
        filters.append(f"drawtext=textfile={path}:expansion=none:fontsize={size}:fontcolor={color}:"
                       f"x={x}:y={y}:line_spacing=6{enable(expr)}")
    clock=f"(t+{offset})"
    phase=f"mod(floor(mod({clock},{loop})/{beat}),3)"
    h=f"eq({phase},0)"
    d=f"eq({phase},1)"
    p=f"eq({phase},2)"
    # Consistent brand and reading zone; layout rotates every loop globally.
    box(0,0,1280,9,accent)
    box(54,78,1172,2,"0x405463")
    text("chapter",f"REAL QUESTIONS KENYA  /  {scene['chapter'].upper()}",85,24,55,32,"0xB4C7D5")
    text("counter",f"STORY {index+1:02} / {total:02}",28,18,55,681,"0xB4C7D5")
    box(55,659,1170,4,"0x405463")
    box(55,659,round(1170*(index+1)/total),4,accent)
    # title and takeaway are original author text. Outline focus changes on
    # each visual beat. A popup temporarily replaces the takeaway to avoid
    # showing the same line twice; its text is sourced from a timed cue.
    geometry=[
        # Headline region, heading x/y, wrapping/font, takeaway region and text.
        ((70,112,1140,208),90,131,34,48,(70,323,1140,125),90,340,52,29),
        ((70,112,540,337),89,137,18,40,(650,112,560,337),669,139,24,30),
        ((70,112,1140,208),"(w-text_w)/2",132,32,47,
         (165,323,950,125),"(w-text_w)/2",337,46,29),
    ]
    for layout,(head,hx,hy,hw,hs,detail,dx,dy,dw,ds) in enumerate(geometry):
        active=f"eq(mod(floor({clock}/{loop}),3),{layout})"
        show_detail=f"({active})*(1-({p}))"
        box(*head,"0x1C3441",expr=active)
        box(*detail,"0x182E3A",expr=show_detail)
        box(*head,"0x294653",expr=f"({active})*({h})")
        box(*detail,"0x314A51",expr=f"({active})*({d})")
        box(*head,accent,4,f"({active})*({h})")
        box(*detail,accent,4,f"({active})*({d})")
        text(f"heading-{layout}",scene["heading"],hw,hs,hx,hy,expr=active)
        text(f"takeaway-{layout}",scene["takeaway"],dw,ds,dx,dy,"0xCFDBE4",show_detail)
    for i,w in enumerate(windows):
        if w.focus!="popup":
            continue
        show=f"gte(t,{w.start})*lt(t,{w.end})"
        box(75,455,1130,106,"0x243F49",expr=show)
        box(75,455,9,106,accent,expr=show)
        text(f"popup-{i}",popup_text(scene,cues,raw_seconds,seconds,w),62,24,100,470,"0xF3F6F4",show)
    return ",".join(filters)
