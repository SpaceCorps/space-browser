"""Validate the actual binary P6 paint export, not an empty or uniform placeholder."""
import pathlib,re,sys
p=pathlib.Path(sys.argv[1])
if not p.is_file() or p.stat().st_size>64*1024*1024:sys.exit(1)
data=p.read_bytes();m=re.match(rb"P6\s+([1-9][0-9]*)\s+([1-9][0-9]*)\s+255\r?\n",data)
if not m:sys.exit(1)
w,h=map(int,m.groups());pixels=data[m.end():]
if not (1<=w<=4096 and 1<=h<=4096 and len(pixels)==w*h*3 and any(pixels[i:i+3]!=pixels[:3] for i in range(3,len(pixels),3))):sys.exit(1)
print(f"Validated {w}x{h} nonuniform P6 framebuffer.")
