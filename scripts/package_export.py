#!/usr/bin/env python3
"""Package a local media export for transfer; optionally create small ZIP pieces."""
import argparse
import hashlib
import math
import shlex
from pathlib import Path
import tempfile
import zipfile

BLOCK = 1024 * 1024
READ_ME = "READ-ME-FIRST.txt"


def digest(path):
    h=hashlib.sha256()
    with path.open("rb") as f:
        for data in iter(lambda:f.read(BLOCK),b""):
            h.update(data)
    return h.hexdigest()


def package_export(media, attachments, output, part_mib=0):
    """Return archive paths; verify that their ordered pieces reconstruct media."""
    media=Path(media).resolve()
    attachments=[Path(p).resolve() for p in attachments]
    output=Path(output).resolve()
    if output.suffix.lower()!=".zip" or not media.is_file() or media.stat().st_size<=0:
        raise ValueError("Use an existing nonempty media file and a .zip output")
    if type(part_mib) is not int or not 0<=part_mib<=512:
        raise ValueError("Part size must be 0–512 MiB")
    if any(not p.is_file() for p in attachments):
        raise ValueError("Every attachment must be an existing file")
    names=[p.name for p in [media,*attachments]]
    if len(set(names+[READ_ME])) != len(names)+1 or output in [media,*attachments]:
        raise ValueError("Package members must have distinct filenames and the output must not overwrite an input")
    output.parent.mkdir(parents=True,exist_ok=True)
    size=media.stat().st_size
    sha=digest(media)
    if part_mib:
        part_bytes=part_mib*BLOCK
        count=math.ceil(size/part_bytes)
        digits=max(2,len(str(count)))
        paths=[output.with_name(f"{output.stem}-part-{i:0{digits}}-of-{count:0{digits}}.zip") for i in range(1,count+1)]
        if set(paths).intersection([media,*attachments]):
            raise ValueError("Split ZIP outputs must not overwrite inputs")
        part_names=[f"media.part-{i:0{digits}}" for i in range(1,count+1)]
        if set(part_names).intersection(names):
            raise ValueError("Attachment conflicts with reserved split filename")
        readme=(f"Extract all {count} ZIPs from this set into one empty directory.\n"
                f"Parts are not independently playable. Combine them in filename order.\n"
                f'Linux/macOS: cat media.part-* > {shlex.quote(media.name)}\n'
                f'Check reconstructed SHA-256: {sha}\n'
                "On any platform, a binary join in ascending part order reconstructs the exact media.\n")
    else:
        paths=[output]
        readme=(f"Extract the archive before playing {media.name}.\n"
                f"Media SHA-256: {sha}\n")
    h=hashlib.sha256()
    # A private temporary directory prevents partial archives being mistaken
    # for a completed handoff and keeps all writes on the destination volume.
    with tempfile.TemporaryDirectory(dir=output.parent,prefix=".transfer-") as tmp:
        staged=[]
        with media.open("rb") as f:
            for i,path in enumerate(paths):
                candidate=Path(tmp)/path.name
                with zipfile.ZipFile(candidate,"w",allowZip64=True) as z:
                    z.writestr(READ_ME,readme,compress_type=zipfile.ZIP_DEFLATED)
                    name=part_names[i] if part_mib else media.name
                    left=min(part_bytes,size-i*part_bytes) if part_mib else size
                    with z.open(name,"w",force_zip64=True) as member:
                        while left:
                            data=f.read(min(BLOCK,left))
                            if not data:
                                raise OSError("Media changed while packaging")
                            member.write(data)
                            left-=len(data)
                    if i==0:
                        for p in attachments:
                            z.write(p,p.name,compress_type=zipfile.ZIP_DEFLATED)
                # Reading the entire media member verifies CRC and exact SHA;
                # check each small attachment as well, without double-reading media.
                with zipfile.ZipFile(candidate) as z:
                    with z.open(name) as member:
                        for data in iter(lambda:member.read(BLOCK),b""):
                            h.update(data)
                    for info in z.infolist():
                        if info.filename!=name:
                            with z.open(info) as member:
                                while member.read(BLOCK):pass
                staged.append(candidate)
            if f.read(1) or h.hexdigest()!=sha or media.stat().st_size!=size:
                raise OSError("Media changed while packaging or archive differs")
        for candidate,path in zip(staged,paths):
            candidate.replace(path)
    return paths


def main(argv=None):
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("media",type=Path)
    p.add_argument("--include",action="append",type=Path,default=[])
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--split-mib",type=int,default=0,help="Split media into independent small ZIP archives")
    a=p.parse_args(argv)
    for path in package_export(a.media,a.include,a.output,a.split_mib):
        print(path)


if __name__=="__main__":
    main()
