#!/usr/bin/env python3
"""Joins style, text, code and fonts into the single page the program carries inside."""
import base64, pathlib
d = pathlib.Path(__file__).parent
f = lambda n: base64.b64encode((d / n).read_bytes()).decode()
fonts = "".join(
    f'@font-face{{font-family:"Readex Pro";font-weight:160 700;src:url(data:font/woff2;base64,{f(n)}) format("woff2");unicode-range:{r}}}'
    for n, r in [
        ("readex-pro-arabic-wght-normal.woff2", "U+0600-06FF,U+0750-077F,U+0870-088E,U+0890-0891,U+0897-08E1,U+08E3-08FF,U+200C-200E,U+2010-2011,U+204F,U+2E41,U+FB50-FDFF,U+FE70-FE74,U+FE76-FEFC"),
        ("readex-pro-latin-wght-normal.woff2", "U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+2000-200B,U+2012-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD"),
    ])
r = lambda n: (d / n).read_text(encoding="utf-8")
page = f"""<!doctype html><html lang="ar" dir="rtl"><head><meta charset="utf-8"><title>Wazn</title><meta name="viewport" content="width=device-width">
<style>{fonts}{r('style.css')}</style></head><body><script>{r('text.js')}
{r('app.js')}</script></body></html>"""
(d.parent / "index.html").write_text(page, encoding="utf-8")
print(len(page) // 1024, "KB")
