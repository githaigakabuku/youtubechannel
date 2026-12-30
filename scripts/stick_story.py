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
ACTIONS = ("alone", "phone", "talk", "confront", "leave", "cry", "walk", "meet", "hug", "hold_hands", "wait", "sit", "pack", "draw")
MOODS = ("auto", "warm", "cold", "overcast", "night", "rain", "golden")
CAMERAS = ("auto", "wide", "medium", "close", "two_shot", "detail", "pan")
EMOTIONS = ("auto", "calm", "happy", "sad", "shocked", "angry", "worried", "relieved")
COMPANIONS = ("partner", "friend", "support")
W, H = 960, 540
INK = "#26383f"
COLORS = ("#b65b36", "#3d8783", "#8067a5", "#466c9d")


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
                or set(shot) - {"setting", "action", "cue", "companion", "mood", "camera", "emotion"}
                or shot["setting"] not in SETTINGS or shot["action"] not in ACTIONS
                or shot.get("companion", "partner") not in COMPANIONS
                or shot.get("mood", "auto") not in MOODS
                or shot.get("camera", "auto") not in CAMERAS
                or shot.get("emotion", "auto") not in EMOTIONS):
            raise ProductionError("Invalid storyboard setting, action, companion, mood, camera or emotion")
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


def figure(draw, x, y, scale, color, pose, phase, facing=1, identity=0, emotion="auto"):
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
    if emotion == "auto":
        emotion = {"cry":"sad","phone":"worried","confront":"shocked","leave":"sad","alone":"worried","hug":"relieved","hold_hands":"happy","meet":"happy"}.get(pose,"calm")
    oval((-40,106,40,119), "#d6c8b6")
    # Two legs, articulated arms, round head, distinctive colored torso.
    if pose in ("sit","draw"):
        line([(0,55),(26*facing,57),(29*facing,108)], "#364957", 7)
        line([(0,55),(9*facing,64),(10*facing,108)], "#364957", 7)
        line([(24*facing,109),(37*facing,109)],INK,8)
        line([(7*facing,109),(17*facing,109)],INK,8)
    else:
        line([(0,55),(13+walking,80),(19+walking*1.25,109)], "#364957", 7)
        line([(0,55),(-13-walking,79),(-19-walking*1.25,109)], "#364957", 7)
        line([(14+walking*1.25,109),(26+walking*1.25,109)], INK, 8)
        line([(-14-walking*1.25,109),(-26-walking*1.25,109)], INK, 8)
    line([(0,-15),(0,56)], INK, 17)
    line([(0,-6),(0,50)], color, 14)
    line([(-4,10),(4,10)], "#f6e8cf", 2)
    skin = ("#f6d7ad","#e6bc94","#f2cca6","#c99872")[identity]
    hair = ("#39474a","#513b37","#74563d","#30373f")[identity]
    if identity == 1:
        oval((-34,-70+bob,34,-2+bob),hair,INK,3)
    oval((-29,-67+bob,29,-9+bob), skin, INK, 3)
    # Different silhouettes preserve character identity through scenes.
    if identity == 0:
        draw.polygon([pt(-28,-47+bob),pt(-27,-64+bob),pt(-12,-73+bob),pt(11,-72+bob),pt(28,-61+bob),pt(27,-50+bob),pt(8,-60+bob),pt(-4,-48+bob),pt(-18,-58+bob)],fill=hair)
    elif identity == 1:
        draw.polygon([pt(-29,-45+bob),pt(-30,-63+bob),pt(-13,-72+bob),pt(12,-72+bob),pt(30,-59+bob),pt(29,-42+bob),pt(10,-61+bob),pt(-11,-50+bob)],fill=hair)
    elif identity == 2:
        for hx,hy in ((-23,-62),(-12,-69),(0,-71),(12,-69),(23,-62)):
            oval((hx-10,hy-8+bob,hx+10,hy+8+bob),hair)
    else:
        draw.polygon([pt(-29,-49+bob),pt(-25,-68+bob),pt(0,-73+bob),pt(25,-68+bob),pt(29,-49+bob)],fill=hair)
        oval((-18,-48+bob,-1,-32+bob),None,INK,2)
        oval((1,-48+bob,18,-32+bob),None,INK,2)
        line([(-1,-40+bob),(1,-40+bob)],INK,2)
    oval((-20,-31+bob,-12,-27+bob),"#e9a991")
    oval((12,-31+bob,20,-27+bob),"#e9a991")
    blink = (phase % 1) > .94
    eye_y = -40+bob
    for ex in (-8, 9):
        if blink or emotion=="sad":
            line([(ex-3,eye_y),(ex+3,eye_y+1)], INK, 2)
        elif emotion=="shocked":
            oval((ex-5,eye_y-5,ex+5,eye_y+5),"#fff5ea",INK,1)
            oval((ex-2,eye_y-2,ex+2,eye_y+2),INK)
        else:
            oval((ex-2,eye_y-2,ex+2,eye_y+3), INK)
    if emotion in ("sad","worried","shocked"):
        line([(-15,-46+bob),(-6,-51+bob)],hair,2)
        line([(6,-51+bob),(15,-46+bob)],hair,2)
    elif emotion=="angry":
        line([(-15,-51+bob),(-5,-45+bob)],hair,3)
        line([(5,-45+bob),(15,-51+bob)],hair,3)
    else:
        line([(-15,-48+bob),(-6,-48+bob)],hair,2)
        line([(6,-48+bob),(15,-48+bob)],hair,2)
    if emotion=="shocked":
        oval((-5,-30+bob,5,-20+bob),INK)
    elif emotion in ("sad","worried","angry"):
        line([(-8,-23+bob),(0,-28+bob),(8,-23+bob)], INK, 2)
    elif emotion=="calm":
        line([(-6,-25+bob),(6,-25+bob)],INK,2)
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
    elif pose in ("pack","draw"):
        line([(0,4),(-17,28),(-12,42)])
        line([(0,4),(17,25),(30*facing,42)])
        if pose=="pack":
            draw.rounded_rectangle([pt(-31,68),pt(31,102)],radius=max(2,round(scale*5)),fill="#a17c57",outline=INK,width=3)
            draw.arc([pt(-12,57),pt(12,80)],180,360,fill=INK,width=3)
        else:
            draw.polygon([pt(-15,47),pt(34,47),pt(30,66),pt(-20,66)],fill="#fff4df",outline=INK)
            line([(5,55),(12,50),(20,59),(27,52)],"#92715b",2)
            line([(26,38),(14,55)],"#8c563b",3)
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


def frame(setting, action, phase, layout, focus, companion="partner", mood="auto", camera="auto", emotion="auto", progress=0.0):
    from PIL import Image, ImageDraw
    image=background(setting).copy()
    d=ImageDraw.Draw(image)
    # Camera switches: establishing, protagonist close, partner close.
    duo = action in ("talk","confront","meet","hug","hold_hands") or (action in ("sit","walk","draw","pack") and companion in ("friend","support"))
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
    if setting == "home" and action in ("talk","wait"):
        # Two cups on a small table, separate from the character silhouettes.
        d.rounded_rectangle((425,324,535,339),radius=5,fill="#9d7c5d")
        d.rectangle((477,339,485,393),fill="#9d7c5d")
        for cx in (453,500):
            d.rounded_rectangle((cx-12,303,cx+12,323),radius=4,fill="#fbf1db",outline="#9d7c5d",width=2)
            d.arc((cx+10,307,cx+20,319),270,90,fill="#9d7c5d",width=2)
            shift=math.sin(phase*6.28)*3
            d.arc((cx-4+shift,284,cx+4+shift,300),90,270,fill="#bda98d",width=2)
    if action in ("sit","draw"):
        for cx in ([x1,x2] if duo else [x1]):
            d.rounded_rectangle((cx-38,305,cx+46,321),radius=4,fill="#a68d70",outline=INK,width=2)
            d.line((cx-25,321,cx-25,390),fill="#a68d70",width=5)
            d.line((cx+35,321,cx+35,390),fill="#a68d70",width=5)
    figure(d,x1+movement,222,s,COLORS[0],action,phase,1,0,emotion)
    if duo:
        identity={"partner":1,"friend":2,"support":3}[companion]
        figure(d,x2,222,s,COLORS[identity],"talk" if action=="confront" else action,phase+.25,-1,identity,"worried" if action=="confront" else "happy" if action in ("hug","hold_hands","meet") else "calm")
    if action in ("hug","hold_hands"):
        # Small hand-drawn heart that rises and settles with the pose.
        hx,hy=480,126+5*math.sin(phase*6.28)
        d.ellipse((hx-16,hy-13,hx+1,hy+4),fill="#c66e78")
        d.ellipse((hx-1,hy-13,hx+16,hy+4),fill="#c66e78")
        d.polygon([(hx-16,hy-4),(hx+16,hy-4),(hx,hy+17)],fill="#c66e78")
    # Camera movement is bounded inside each beat. Close-up framing preserves the lower caption zone.
    from story_cinema import cinematic_view
    return cinematic_view(image, action, phase, layout, focus, mood, camera, progress,
                          duo, x1+movement, x2)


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
                image=frame(shot["setting"],shot["action"],t/1.8,w.layout,w.focus,
                            shot.get("companion","partner"),shot.get("mood","auto"),
                            shot.get("camera","auto"),shot.get("emotion","auto"),
                            (t-w.start)/max(1,w.end-w.start))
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
