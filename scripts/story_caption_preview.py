#!/usr/bin/env python3
"""Make a captioned stick-story review copy; preserve the clean production master."""
import argparse
from pathlib import Path
import subprocess
import tempfile

from produce_episode import read_srt, ProductionError

HEADER = """[Script Info]
ScriptType: v4.00+
PlayResX: 1280
PlayResY: 720
WrapStyle: 2
ScaledBorderAndShadow: yes

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Main,DejaVu Sans,42,&H00FFFFFF,&H00FFFFFF,&H0026383F,&H70000000,-1,0,0,0,100,100,0,0,1,4,1,2,50,50,54,1
Style: Label,DejaVu Sans,18,&H00FFFFFF,&H00FFFFFF,&H0026383F,&H70000000,-1,0,0,0,100,100,1,0,3,2,0,7,32,32,28,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
"""


def timestamp(seconds):
    cs=round(seconds*100)
    return f"{cs//360000}:{cs//6000%60:02}:{cs//100%60:02}.{cs%100:02}"


def ass_text(cues, fiction=False):
    """Approximate short phrase timings inside accurately measured SRT cues."""
    events=[]
    if fiction:
        events.append("Dialogue: 1,0:00:00.00,0:00:03.00,Label,,0,0,0,,ORIGINAL FICTIONAL STORY")
    previous=0
    for cue in cues:
        start,end=cue["start"],cue["end"]
        if start < previous - .001 or end <= start:
            raise ProductionError("Overlapping or invalid captions")
        previous=end
        words=(cue["text"].replace("{","(").replace("}",")").replace("\\","/")).split()
        groups=[words[i:i+5] for i in range(0,len(words),5)]
        weights=[sum(len(w)+1 for w in group) for group in groups]
        total=sum(weights)
        cursor=start
        for i,(group,weight) in enumerate(zip(groups,weights)):
            stop=end if i==len(groups)-1 else cursor+(end-start)*weight/total
            text=" ".join(group)
            if len(group)>1:
                text=" ".join(group[:-1])+r" {\c&H007BE1FF&}"+group[-1]+r"{\c&H00FFFFFF&}"
            if timestamp(stop)!=timestamp(cursor):
                events.append(f"Dialogue: 0,{timestamp(cursor)},{timestamp(stop)},Main,,0,0,0,,"+
                              r"{\fscx92\fscy92\t(0,100,\fscx100\fscy100)}"+text)
            cursor=stop
    return HEADER+"\n".join(events)+"\n"


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--master",type=Path,required=True)
    p.add_argument("--captions",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--fiction",action="store_true")
    a=p.parse_args()
    output=a.output.resolve()
    if output.exists() or output==a.master.resolve() or output.suffix.lower()!=".mp4":
        p.error("Choose a new MP4 output, not the clean master")
    output.parent.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        directory=Path(tmp)
        (directory/"captions.ass").write_text(ass_text(read_srt(a.captions),a.fiction),encoding="utf-8")
        rendered=directory/"preview.mp4"
        subprocess.run(["ffmpeg","-nostdin","-v","error","-y","-i",str(a.master.resolve()),
                        "-vf","ass=captions.ass","-c:v","libx264","-preset","veryfast",
                        "-crf","21","-threads","3","-c:a","copy","-movflags","+faststart",str(rendered)],
                       cwd=directory,check=True)
        rendered.replace(output)


if __name__=="__main__":
    main()
