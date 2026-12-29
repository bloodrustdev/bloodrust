from pathlib import Path
import base64,re

site=Path(__file__).resolve().parent
base=(site/"template.html").read_text()

def uri(name):
 files={"desk.avif":"bloodrust-guardian-inline-1280.avif","mobile2.avif":"bloodrust-guardian-inline-mobile.avif"}
 return "data:image/avif;base64,"+base64.b64encode((site/"assets"/files[name]).read_bytes()).decode()
def full(ext):
 return ", ".join(f"/assets/bloodrust-guardian-{n}.{ext} {n}w" for n in [1280,1600,1920,2560])
def mobile(ext):
 return f"/assets/bloodrust-guardian-mobile.{ext} 520w, /assets/bloodrust-guardian-mobile-2x.{ext} 720w"

def source(attrs):
 return "<source "+attrs+">"
def ext(fmt,kind,media):
 ss=mobile(fmt) if kind=="mobile" else full(fmt)
 mime={"avif":"image/avif","webp":"image/webp","jpg":"image/jpeg"}[fmt]
 return source((f'media="{media}" ' if media else "")+f'type="{mime}" srcset="{ss}" sizes="100vw"')
def pre(kind,media):
 ss=mobile("avif") if kind=="mobile" else full("avif")
 default="/assets/bloodrust-guardian-mobile-2x.avif" if kind=="mobile" else "/assets/bloodrust-guardian-1920.avif"
 return f'<link rel="preload" as="image" type="image/avif" media="{media}" href="{default}" imagesrcset="{ss}" imagesizes="100vw" fetchpriority="high">'

large="(min-width:769px) and (min-resolution:1.5dppx), (min-width:1920px)"
# Use two non-overlapping desktop conditions that also match below.
hi="(min-width:768.02px) and (min-resolution: 1.5dppx)"
wide="(min-width:1920px)"

def build(kind):
 s=re.sub(r'<link rel="preload"[^\n]*\n',"",base)
 sources=[]
 preloads=[]
 if kind=="desktop":
   sources += [ext("avif","mobile","(max-width:768px)")]
   preloads += [pre("mobile","(max-width:768px)")]
 else:
   sources += [source(f'media="(max-width:768px)" type="image/avif" srcset="{uri("mobile2.avif")}"')]
 sources += [
   ext("avif","desktop",hi),
   ext("avif","desktop",wide),
 ]
 preloads += [pre("desktop",hi),pre("desktop",wide)]
 if kind=="desktop":
   sources += [source(f'type="image/avif" srcset="{uri("desk.avif")}"')]
 else:
   sources += [ext("avif","desktop",None)]
   preloads += [pre("desktop","(min-width:768.02px) and (max-width:1919.98px) and (max-resolution:1.49dppx)")]
 sources += [
   ext("webp","mobile","(max-width:768px)"),
   ext("webp","desktop",None),
   ext("jpg","mobile","(max-width:768px)"),
 ]
 pic='<picture class="hero-art" aria-hidden="true">\n'+"\n".join(sources)+f'\n<img src="/assets/bloodrust-guardian-1280.jpg" srcset="{full("jpg")}" sizes="100vw" width="1280" height="720" alt="" fetchpriority="high">\n</picture>'
 s=re.sub(r'<picture class="hero-art".*?</picture>',lambda _:pic,s,flags=re.S)
 return s.replace('<link rel="alternate"',"\n".join(preloads)+'\n<link rel="alternate"',1)

(site/"index.html").write_text(build("desktop"))
(site/"mobile.html").write_text(build("mobile"))
print({p:(site/p).stat().st_size for p in ["index.html","mobile.html"]})
