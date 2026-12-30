"""Original, low-memory, procedural stick-figure animation for YouCash.
Only named settings/actions are supported; there is no external media or code.
Pillow is optional and only imported when this visual mode is used.
"""
import math
import subprocess
import tempfile
from functools import lru_cache

from documentary_rhythm import rhythm_windows
from produce_episode import ProductionError

SETTINGS = ("home", "street", "cafe", "park", "bedroom")
ACTIONS = ("alone", "phone", "talk", "confront", "leave", "cry", "walk", "meet", "hug", "hold_hands")
W, H = 960, 540
INK = "#26383f"
COLORS = ("#b65b36", "#3d8783", "#8067a5")


def validate_storyboard(scene, required=False):
    shots = scene.get("storyboard")
    if shots is None and not required:
        return
    if not isinstance(shots, list) or not 1 <= len(shots) <= 40:
        raise ProductionError("Stick story needs 1–40 storyboard shots per scene")
    timed = ["cue" in shot for shot in shots if isinstance(shot, dict)]
    if any(timed) and not all(timed):
        raise ProductionError("Use cue timing on every shot or none")
    previous = 0
    for shot in shots:
        if (not isinstance(shot, dict) or not {"setting", "action"} <= set(shot)
                or set(shot) - {"setting", "action", "cue", "companion"}
                or shot["setting"] not in SETTINGS or shot["action"] not in ACTIONS
                or shot.get("companion", "partner") not in ("partner", "friend")):
            raise ProductionError("Each storyboard shot needs a supported setting and action; optional companion is partner/friend")
        if "cue" in shot:
            cue = shot["cue"]
            if type(cue) is not int or not previous < cue <= 1000 or (previous == 0 and cue != 1):
                raise ProductionError("Shot cue numbers must start at 1 and increase")
            previous = cue


def pick_shot(shots, cues, raw_seconds, seconds, window):
    """Optional one-based spoken cue triggers, quantized to the global rhythm."""
    if "cue" not in shots[0]:
        return shots[min(len(shots)-1, int(window.start*len(shots)/seconds))]
    if shots[-1]["cue"] > len(cues):
        raise ProductionError("Storyboard cue exceeds number of spoken chunks")
    instant = (window.start + window.end) / 2 * raw_seconds / seconds
    selected = shots[0]
    for shot in shots:
        if cues[shot["cue"]-1]["start"] <= instant:
            selected = shot
        else:
            break
    return selected


def figure(draw, x, y, scale, color, pose, phase, facing=1, identity=0):
    # Coordinates are rig-local, not copied from another animation.
    def pt(a, b):
        return (round(x+a*scale), round(y+b*scale))
    def line(points, fill=INK, width=7):
        draw.line([pt(*p) for p in points], fill=fill, width=max(2, round(width*scale)), joint="curve")
    def oval(rect, fill, outline=None, width=3):
        a,b,c,d = rect
        draw.ellipse([pt(a,b),pt(c,d)], fill=fill, outline=outline, width=max(1,round(width*scale)))
    walking = math.sin(phase*2*math.pi)*25 if pose in ("walk", "leave", "meet") else 0
    bob = -abs(walking)*.13 + 1.8*math.sin(phase*2*math.pi)
    oval((-40,106,40,119), "#d6c8b6")
    # Two legs, articulated arms, round head, distinctive colored torso.
    line([(0,55),(13+walking,80),(19+walking*1.25,109)], "#364957", 7)
    line([(0,55),(-13-walking,79),(-19-walking*1.25,109)], "#364957", 7)
    line([(14+walking*1.25,109),(26+walking*1.25,109)], INK, 8)
    line([(-14-walking*1.25,109),(-26-walking*1.25,109)], INK, 8)
    line([(0,-15),(0,56)], INK, 17)
    line([(0,-6),(0,50)], color, 14)
    line([(-4,10),(4,10)], "#f6e8cf", 2)
    skin = ("#f6d7ad","#e6bc94","#f2cca6")[identity]
    hair = ("#39474a","#513b37","#74563d")[identity]
    if identity == 1:
        oval((-34,-70+bob,34,-2+bob),hair,INK,3)
    oval((-29,-67+bob,29,-9+bob), skin, INK, 3)
    # Different silhouettes preserve character identity through scenes.
    if identity == 0:
        draw.polygon([pt(-28,-47+bob),pt(-27,-64+bob),pt(-12,-73+bob),pt(11,-72+bob),pt(28,-61+bob),pt(27,-50+bob),pt(8,-60+bob),pt(-4,-48+bob),pt(-18,-58+bob)],fill=hair)
    elif identity == 1:
        draw.polygon([pt(-29,-45+bob),pt(-30,-63+bob),pt(-13,-72+bob),pt(12,-72+bob),pt(30,-59+bob),pt(29,-42+bob),pt(10,-61+bob),pt(-11,-50+bob)],fill=hair)
    else:
        for hx,hy in ((-23,-62),(-12,-69),(0,-71),(12,-69),(23,-62)):
            oval((hx-10,hy-8+bob,hx+10,hy+8+bob),hair)
    oval((-20,-31+bob,-12,-27+bob),"#e9a991")
    oval((12,-31+bob,20,-27+bob),"#e9a991")
    blink = (phase % 1) > .94
    eye_y = -40+bob
    for ex in (-8, 9):
        if blink:
            line([(ex-3,eye_y),(ex+3,eye_y)], INK, 2)
        else:
            oval((ex-2,eye_y-2,ex+2,eye_y+3), INK)
    sad = pose in ("cry", "confront", "phone")
    if sad:
        line([(-15,-47+bob),(-6,-50+bob)],hair,2)
        line([(6,-50+bob),(15,-47+bob)],hair,2)
    else:
        line([(-15,-48+bob),(-6,-48+bob)],hair,2)
        line([(6,-48+bob),(15,-48+bob)],hair,2)
    if sad:
        line([(-8,-23+bob),(0,-28+bob),(8,-23+bob)], INK, 2)
    else:
        line([(-8,-28+bob),(0,-23+bob),(8,-28+bob)], INK, 2)
    if pose == "phone":
        line([(0,4),(-18*facing,29),(20*facing,17)])
        line([(0,7),(22*facing,33),(28*facing,16)])
        a,b = pt(22*facing-6,1); c,d = pt(22*facing+13,23)
        draw.rounded_rectangle((a,b,c,d),radius=3,fill="#354a55",outline=INK,width=2)
        draw.line([pt(22*facing-2,5),pt(22*facing+8,5)],fill="#a8dcd5",width=2)
    elif pose in ("talk", "confront", "meet", "hug", "hold_hands"):
        reach = 48 if pose in ("hug","hold_hands") else 35+5*math.sin(phase*2*math.pi)
        line([(0,4),(22*facing,22),(reach*facing,13 if pose!="hold_hands" else 45)])
        line([(0,5),(-17*facing,34),(-23*facing,48)])
    elif pose == "cry":
        line([(0,5),(18,15),(14,-20)])
        line([(0,5),(-20,17),(-14,-21)])
        tear = (phase % 1)*18
        oval((12,-37+tear,16,-28+tear), "#75b6d9")
    else:
        line([(0,4),(-17,24),(-23-walking*.6,47)])
        line([(0,4),(17,24),(23+walking*.6,47)])


@lru_cache(maxsize=12)
def background(setting):
    from PIL import Image, ImageDraw
    image = Image.new("RGB", (W,H), "#f5ead7" if setting != "bedroom" else "#e3dfed")
    d = ImageDraw.Draw(image)
    d.rectangle((0,394,W,H),fill="#e9dcc8" if setting!="bedroom" else "#d1cadf")
    d.line((0,394,W,394),fill="#c9bda9",width=3)
    # Warm light, set dressing and gentle perspective.
    for x in range(-300,1200,150):
        d.line((W//2+(x-W//2)*.22,394,x,H),fill="#ded1bc" if setting!="bedroom" else "#c5bfd5",width=2)
    for y in (432,478,530):
        d.line((0,y,W,y),fill="#ded1bc" if setting!="bedroom" else "#c5bfd5",width=2)
    if setting in ("park","street"):
        d.ellipse((744,22,860,138),fill="#f9dd9f")
        d.ellipse((758,36,846,124), fill="#f4cb77")
        for x,y in ((120,86),(375,58),(605,96)):
            for dx,dy,r in ((0,0,24),(27,-9,29),(52,4,21)):
                d.ellipse((x+dx-r,y+dy-r,x+dx+r,y+dy+r),fill="#fff4df")
        for x in (85,850):
            d.rectangle((x-7,240,x+7,394),fill="#a68f74")
            for dx,dy in ((-42,-10),(0,-35),(40,0)):
                d.ellipse((x+dx-47,202+dy-47,x+dx+47,202+dy+47),fill="#acc0a3")
        if setting=="street":
            d.rectangle((185,180,315,394),fill="#d6b8a2")
            d.rectangle((645,155,775,394),fill="#c5c4b8")
            for x in (208,257,667,718):
                for y in (205,260,315):
                    d.rectangle((x,y,x+23,y+36),fill="#faf1da")
                    d.line((x+11,y,x+11,y+36),fill="#b9a48b",width=2)
        else:
            d.rounded_rectangle((385,343,575,362),radius=4,fill="#af8f6c")
            d.rectangle((404,362,414,392),fill="#af8f6c")
            d.rectangle((546,362,556,392),fill="#af8f6c")
    else:
        d.rounded_rectangle((60,66,280,234),radius=8,fill="#d2e3df",outline="#bca688",width=5)
        d.line((170,70,170,230),fill="#bca688",width=4)
        d.line((65,150,276,150),fill="#bca688",width=4)
        d.polygon([(65,72),(115,72),(152,230),(65,230)],fill="#f9e8c8")
        d.line((60,55,282,55),fill="#8e7965",width=5)
        d.rounded_rectangle((370,73,529,160),radius=5,fill="#d0b89e",outline="#a88e75",width=4)
        d.rectangle((379,83,520,150),fill="#fcf1d9")
        d.polygon([(391,145),(427,104),(456,137),(489,96),(511,145)],fill="#9db3a1")
        d.line((387,145,514,145),fill="#a48c70",width=3)
        if setting=="cafe":
            d.rounded_rectangle((640,230,890,251),radius=6,fill="#c49b79")
            d.rectangle((752,251,768,394),fill="#b28d70")
            d.rounded_rectangle((690,203,732,230),radius=4,fill="#fcf4df",outline="#a48c70",width=2)
            d.arc((729,207,745,226),start=270,end=90,fill="#a48c70",width=3)
            d.polygon([(781,217),(823,214),(840,231),(797,234)],fill="#fff5dd",outline="#977b65")
            d.line((795,222,824,218),fill="#9ca8a1",width=2)
            for x in (688,790):
                d.line((x,0,x,93),fill="#a88b6c",width=3)
                d.polygon([(x-24,110),(x-11,92),(x+11,92),(x+24,110)],fill="#dda960")
        elif setting=="bedroom":
            d.rounded_rectangle((650,256,900,375),radius=15,fill="#bba9c4")
            d.rounded_rectangle((662,265,750,296),radius=10,fill="#fff4e4")
            d.rectangle((632,230,649,383),fill="#9987a0")
            d.rounded_rectangle((664,304,894,369),radius=8,fill="#9a91ba")
            for y in (321,344):
                d.line((674,y,882,y),fill="#c8bfd9",width=3)
        else:
            d.rounded_rectangle((665,258,900,374),radius=16,fill="#bfcec0")
            d.rounded_rectangle((675,273,758,327),radius=12,fill="#a9bcae")
            d.rounded_rectangle((763,273,890,327),radius=12,fill="#a9bcae")
            d.rounded_rectangle((688,277,737,319),radius=6,fill="#d69d72")
            d.rounded_rectangle((795,280,845,319),radius=6,fill="#91a5bb")
            d.rounded_rectangle((680,363,874,379),radius=5,fill="#a98a6e")
    return image


def frame(setting, action, phase, layout, focus, companion="partner"):
    from PIL import Image, ImageDraw
    image=background(setting).copy()
    d=ImageDraw.Draw(image)
    # Camera switches: establishing, protagonist close, partner close.
    duo = action in ("talk","confront","meet","hug","hold_hands")
    sep = 142 if action in ("hug","hold_hands") else 235
    movement = 30*math.sin(phase*2*math.pi) if action in ("walk","leave") else 0
    x1 = W/2-sep/2 if duo else W/2
    x2 = W/2+sep/2
    s = 1.55
    if focus == "takeaway":
        x1 -= 28
    elif focus == "popup" and duo:
        x2 += 25
    if action=="confront":
        d.line((480,195,458,237,486,230,468,270),fill="#c96956",width=6)
    if setting == "home" and action == "talk":
        # Two cups on a small table, separate from the character silhouettes.
        d.rounded_rectangle((425,324,535,339),radius=5,fill="#9d7c5d")
        d.rectangle((477,339,485,393),fill="#9d7c5d")
        for cx in (453,500):
            d.rounded_rectangle((cx-12,303,cx+12,323),radius=4,fill="#fbf1db",outline="#9d7c5d",width=2)
            d.arc((cx+10,307,cx+20,319),270,90,fill="#9d7c5d",width=2)
            shift=math.sin(phase*6.28)*3
            d.arc((cx-4+shift,284,cx+4+shift,300),90,270,fill="#bda98d",width=2)
    figure(d,x1+movement,222,s,COLORS[0],action,phase,1,0)
    if duo:
        identity=2 if companion=="friend" else 1
        figure(d,x2,222,s,COLORS[identity],"talk" if action=="confront" else action,phase+.25,-1,identity)
    if action in ("hug","hold_hands"):
        # Small hand-drawn heart that rises and settles with the pose.
        hx,hy=480,126+5*math.sin(phase*6.28)
        d.ellipse((hx-16,hy-13,hx+1,hy+4),fill="#c66e78")
        d.ellipse((hx-1,hy-13,hx+16,hy+4),fill="#c66e78")
        d.polygon([(hx-16,hy-4),(hx+16,hy-4),(hx,hy+17)],fill="#c66e78")
    # Visible focus changes use camera crops; keep feet/head and caption zone.
    if focus == "takeaway":
        crop=(45,15,915,504)
        image=image.crop(crop).resize((W,H),Image.Resampling.LANCZOS)
    elif focus == "popup":
        crop=(25,0,935,512)
        image=image.crop(crop).resize((W,H),Image.Resampling.LANCZOS)
    if layout == 1 and focus == "heading":
        crop=(115,33,845,444)
        image=image.crop(crop).resize((W,H),Image.Resampling.LANCZOS)
    elif layout == 2 and focus == "heading":
        crop=(55,0,905,478)
        image=image.crop(crop).resize((W,H),Image.Resampling.LANCZOS)
    return image


def encode(scene, audio, directory, temporary, seconds, raw_seconds, fps, offset, beat, loop, cues=()):
    try:
        from PIL import Image
    except ImportError as exc:
        raise ProductionError("Stick story needs Pillow: install pillow in the existing Piper environment") from exc
    validate_storyboard(scene, required=True)
    windows=list(rhythm_windows(offset,seconds,beat,loop))
    shots=scene["storyboard"]
    rate=1 if fps==1 else 12 if fps==24 else 10
    tempo=raw_seconds/seconds
    command=["ffmpeg","-nostdin","-v","error","-y","-f","rawvideo","-pixel_format","rgb24",
             "-video_size",f"{W}x{H}","-framerate",str(rate),"-i","pipe:0","-i",str(audio),
             "-filter_threads","1","-vf",f"scale=1280:720:flags=bicubic,fps={fps},format=yuv420p",
             "-af",f"atempo={tempo:.9f},aresample=48000,apad,atrim=duration={seconds}",
             "-t",str(seconds),"-c:v","libx264","-preset","ultrafast","-threads","2","-crf","23",
             "-c:a","aac","-b:a","96k","-ac","2","-movflags","+faststart",str(temporary)]
    with tempfile.TemporaryFile() as log:
        proc=subprocess.Popen(command,cwd=directory,stdin=subprocess.PIPE,stdout=subprocess.DEVNULL,stderr=log)
        try:
            wi=0
            for i in range(seconds*rate):
                t=i/rate
                while wi+1<len(windows) and t>=windows[wi].end:
                    wi+=1
                w=windows[wi]
                shot=pick_shot(shots,cues,raw_seconds,seconds,w)
                image=frame(shot["setting"],shot["action"],t/1.8,w.layout,w.focus,shot.get("companion","partner"))
                proc.stdin.write(image.tobytes())
            proc.stdin.close()
            code=proc.wait()
        except BaseException:
            proc.kill()
            proc.wait()
            if proc.stdin and not proc.stdin.closed:
                try:
                    proc.stdin.close()
                except OSError:
                    pass
            raise
        if code:
            log.seek(0)
            raise ProductionError("Stick animation encoding failed: "+log.read().decode(errors="replace")[-1000:])
