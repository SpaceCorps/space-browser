#!/usr/bin/env python3
"""Generate tiny synthetic codec fixtures. Optional development-only Pillow; no user assets."""
from pathlib import Path
from PIL import Image

out=Path(__file__).parent
rgba=Image.new("RGBA",(2,2))
rgba.putdata([(255,0,0,255),(0,128,255,128),(0,0,0,0),(255,255,255,255)])
rgba.save(out/"rgba.png")
rgba.save(out/"rgba.webp",lossless=True,exact=True)
edge=Image.new("RGBA",(2,1)); edge.putdata([(255,0,0,255),(0,0,255,0)]); edge.save(out/"alpha-edge.png")
palette=Image.new("P",(2,1)); palette.putdata([0,1]); palette.putpalette([255,0,0,0,255,0]+[0]*762); palette.save(out/"palette.png",transparency=bytes([255,0]))
Image.new("LA",(1,1),(123,77)).save(out/"grayscale-alpha.png")
Image.new("I;16",(1,1),0xABCD).save(out/"gray16.png")
rgb=Image.new("RGB",(8,8),(220,90,35)); rgb.save(out/"baseline.jpg",quality=95,subsampling=0); rgb.save(out/"progressive.jpg",quality=95,progressive=True,subsampling=0); rgb.save(out/"lossy.webp",quality=95)
Image.new("L",(8,8),144).save(out/"grayscale.jpg",quality=95)
second=Image.new("RGBA",(2,2),(0,255,0,255)); rgba.save(out/"animated.png",save_all=True,append_images=[second],duration=100,loop=0)
rgba.save(out/"animated.webp",save_all=True,append_images=[second],duration=100,loop=0,lossless=True)
