#!/usr/bin/env python3
"""Source of the built-in presets. Run it after a change; it writes app/src/presets.json.

Each equaliser preset is a list of filters: kind, frequency (Hz), gain (dB), width (Q).
hp/lp cut below/above, ls/hs are shelves, pk is a bell. The tuning is Wazn's own, built on the usual
ranges: rumble below 80 Hz, chest 100-200, mud 250-500, nose 800-1500, clarity 2-5 k, s sounds 5-8 k,
air above 10 k. `pre` is worked out here so that every preset is as loud as no equaliser at all.
"""
import cmath, json, math, pathlib

KIND = dict(hp="highpass", lp="lowpass", ls="lowshelf", hs="highshelf", pk="peak")
MIC, GAME, CHAT, MEDIA = ["mic"], ["game"], ["chat"], ["media", "aux"]
P = [
 # --- microphone ---
 ("m_natural", MIC, "طبيعي محسّن", "Natural plus", "hp 80 0 .7, pk 180 1 .9, pk 350 -2.5 1.1, pk 900 -1 1.2, pk 3400 2 .8, hs 10000 1.5 .7"),
 ("m_clear", MIC, "واضح", "Clear", "hp 95 0 .7, pk 260 -2.5 1, pk 520 -1.5 1.2, pk 2400 1.5 1, pk 4300 3 .9, hs 11000 2 .7"),
 ("m_broadcast", MIC, "مذيع", "Broadcast", "hp 65 0 .8, pk 120 3.5 .9, pk 340 -3.5 1, pk 850 -1.5 1.2, pk 3800 3 .8, pk 6800 -1.5 2.5, hs 11000 2.5 .7"),
 ("m_deep", MIC, "صوت عميق", "Deep voice", "hp 50 0 .7, ls 135 4 .8, pk 480 -3 1, pk 1100 -1.5 1.2, pk 2900 1.5 1, hs 9500 -.5 .7"),
 ("m_warm", MIC, "دافي", "Warm", "hp 65 0 .7, pk 190 2.5 .8, pk 450 -1.5 1.2, pk 2800 -1 1, pk 4600 .8 1, hs 8500 -2 .7"),
 ("m_headset", MIC, "مايك سماعة", "Headset microphone", "hp 85 0 .7, pk 170 3 .9, pk 950 -2.5 1.2, pk 2100 1 1, pk 4000 2 1, pk 7000 -2.5 2, hs 10500 3 .7"),
 ("m_desk", MIC, "مايك طاولة", "Desk microphone", "hp 100 0 .8, pk 210 -2.5 1, pk 420 -3 1, pk 3000 2.5 .8, pk 7500 -1.5 2, hs 12000 1 .7"),
 ("m_nasal", MIC, "بدون خنّة", "Less nasal", "hp 85 0 .7, pk 180 1.5 .9, pk 1000 -4.5 1.5, pk 1650 -2.5 2, pk 3800 2 1, hs 10000 1.5 .7"),
 ("m_boxy", MIC, "بدون كتمة", "Less muffled", "hp 100 0 .7, pk 300 -4 .9, pk 620 -3 1.2, pk 2500 2 1, pk 4800 3.5 .9, hs 10000 3 .7"),
 ("m_soft", MIC, "بدون صفير السين", "Softer S sounds", "hp 80 0 .7, pk 300 -1 1, pk 3300 1 1, pk 6200 -5 1.8, pk 8300 -4 1.6, hs 11500 -1.5 .7"),
 ("m_shotcall", MIC, "كولات سريعة", "Call-outs", "hp 150 0 .8, pk 260 -4 1, pk 1800 2.5 1, pk 3200 4 .8, pk 5800 1 1.2, hs 9500 -3 .7"),
 ("m_radio", MIC, "لاسلكي", "Walkie-talkie", "hp 420 0 .9, hp 420 0 .9, pk 1100 3 1, pk 1900 6 1.4, pk 2600 3 1.2, lp 3300 0 .9, lp 3300 0 .9"),
 # --- games, by kind ---
 ("g_steps", GAME, "خطوات الأقدام", "Footsteps", "ls 85 -8 .8, pk 260 -2.5 1, pk 1700 2 1, pk 2900 4.5 .8, pk 4600 2.5 1.1, hs 9500 -2 .7"),
 ("g_fps", GAME, "شوتر تنافسي", "Competitive shooter", "ls 90 -5 .8, pk 300 -2 1, pk 1500 1.5 1, pk 3000 3.5 .8, pk 5200 1.5 1.2, hs 10000 -1 .7"),
 ("g_cinema", GAME, "سينمائي", "Cinematic", "ls 75 4 .8, pk 280 -1.5 1, pk 900 -1 1, pk 2800 1.5 .9, hs 9000 2.5 .7"),
 ("g_bass", GAME, "بيس قوي", "Strong bass", "ls 95 6 .8, pk 260 -2 1, pk 3000 1 1, hs 9500 1.5 .7"),
 ("g_story", GAME, "قصة وحوارات", "Story and dialogue", "ls 90 1 .8, pk 260 -2 1, pk 1300 1.5 .9, pk 2800 2.5 .8, hs 9500 1 .7"),
 ("g_race", GAME, "سباقات", "Racing", "ls 100 3.5 .8, pk 320 -2.5 1, pk 2200 1.5 1, pk 5000 2 1, hs 11000 1 .7"),
 ("g_horror", GAME, "رعب", "Horror", "ls 70 2.5 .8, pk 240 -1.5 1, pk 1800 2 .9, pk 4200 2.5 .9, hs 9500 2.5 .7"),
 ("g_night", GAME, "هدوء الليل", "Night", "ls 120 -10 .7, pk 1200 1.5 .8, pk 2800 2 .8, hs 9000 -3 .7"),
 # --- games, by name ---
 ("g_valorant", GAME, "Valorant", "Valorant", "ls 60 -6 .8, pk 115 2.5 1.4, pk 300 -2.5 1, pk 2400 3.5 .9, pk 4000 3 1.1, pk 8500 -2 1.2"),
 ("g_cs2", GAME, "Counter-Strike 2", "Counter-Strike 2", "ls 75 -6 .8, pk 220 -2 1, pk 1600 2.5 1, pk 3000 4 .9, pk 5200 1.5 1.2, hs 9500 -2 .7"),
 ("g_cod", GAME, "Call of Duty / Warzone", "Call of Duty / Warzone", "ls 60 -8 .8, pk 105 2.5 1.5, pk 260 -3.5 1, pk 1300 1.5 1, pk 2700 4.5 .9, pk 4600 2 1.2, hs 8500 -3 .7"),
 ("g_fortnite", GAME, "Fortnite", "Fortnite", "ls 90 -5 .8, pk 300 -2 1, pk 800 1 1, pk 2300 3 .9, pk 4200 3.5 1, hs 9500 .5 .7"),
 ("g_apex", GAME, "Apex Legends", "Apex Legends", "ls 100 -7 .8, pk 260 -2 1, pk 650 1.5 1.1, pk 1900 3 1, pk 3500 4 .9, hs 9500 -2 .7"),
 ("g_pubg", GAME, "PUBG", "PUBG", "ls 90 -7 .8, pk 300 -2 1, pk 2100 5 1, pk 3800 2.5 1.1, hs 8500 -2 .7"),
 ("g_r6", GAME, "Rainbow Six Siege", "Rainbow Six Siege", "ls 70 -4 .8, pk 160 2 1.2, pk 380 -1.5 1.1, pk 1500 2.5 1, pk 3200 4 .9, pk 6000 1.5 1.2"),
 ("g_ow", GAME, "Overwatch", "Overwatch", "ls 90 -4 .8, pk 350 -2 1, pk 1800 2.5 .9, pk 3500 3 .9, hs 9500 -1 .7"),
 ("g_rust", GAME, "Rust", "Rust", "ls 80 -6 .8, pk 240 -1 1, pk 550 1.5 1, pk 2200 3.5 .9, pk 4000 3 1, hs 10000 -1 .7"),
 ("g_fc", GAME, "EA FC", "EA FC", "ls 95 2.5 .8, pk 320 -2 1, pk 1500 1.5 1, pk 3000 2 .9, hs 9000 1.5 .7"),
 ("g_rl", GAME, "Rocket League", "Rocket League", "ls 90 3 .8, pk 260 -2 1, pk 2000 1.5 1, pk 5000 2 1, hs 11000 1 .7"),
 ("g_gta", GAME, "GTA V", "GTA V", "ls 85 4 .8, pk 280 -2 1, pk 1400 1 1, pk 2800 2 .9, hs 9500 1.5 .7"),
 ("g_minecraft", GAME, "Minecraft", "Minecraft", "ls 70 -2 .8, pk 260 .8 1, pk 2400 2.5 .9, pk 4800 2 1, hs 10000 .5 .7"),
 ("g_lol", GAME, "League of Legends / Dota", "League of Legends / Dota", "ls 80 -1.5 .8, pk 330 -2 1, pk 1800 2 .9, pk 3200 2 1, hs 9500 1 .7"),
 # --- chat ---
 ("c_clear", CHAT, "كلام واضح", "Clear speech", "hp 110 0 .7, pk 280 -3 1, pk 2200 2.5 .9, pk 3800 2.5 1, hs 9500 -1 .7"),
 ("c_bad", CHAT, "مايكهم رديء", "Bad microphones", "hp 140 0 .8, pk 380 -3.5 1, pk 1100 -2 1.2, pk 2600 3 .9, pk 6500 -3.5 1.4, hs 8500 -4 .7"),
 ("c_soft", CHAT, "بدون حدّة", "Less harsh", "hp 90 0 .7, pk 220 1 .9, pk 3200 -3 1, pk 5500 -4 1.1, hs 8500 -4 .7"),
 ("c_full", CHAT, "صوت ممتلئ", "Fuller voices", "hp 65 0 .7, pk 160 3.5 .8, pk 420 -1.5 1.1, pk 2800 1 1"),
 # --- media ---
 ("p_music", MEDIA, "أغاني", "Music", "ls 85 3.5 .8, pk 300 -1.5 .9, pk 2600 .8 .9, hs 9000 3 .7"),
 ("p_bass", MEDIA, "بيس", "Bass", "ls 95 6.5 .8, pk 280 -2 1, pk 3000 .8 1, hs 9500 1.5 .7"),
 ("p_vocal", MEDIA, "صوت المغني", "Vocals forward", "ls 80 -1.5 .8, pk 300 -2 1, pk 1600 1.5 .9, pk 3200 3 .9, hs 10000 1.5 .7"),
 ("p_voice", MEDIA, "كلام وبودكاست", "Speech and podcasts", "hp 80 0 .7, pk 250 -2 1, pk 1800 1.5 .9, pk 3400 2.5 .9, hs 9000 -1 .7"),
 ("p_movie", MEDIA, "أفلام", "Films", "ls 80 4 .8, pk 280 -2 1, pk 1500 1.5 .9, pk 2900 2 .9, hs 9500 1.5 .7"),
 ("p_acoustic", MEDIA, "آلات هادية", "Acoustic", "ls 90 1 .8, pk 220 1 .9, pk 500 -1 1, pk 3000 1.5 .9, hs 9500 2.5 .7"),
]
def C(on=True, amount=40): return {"on": on, "manual": False, "amount": amount}
def G(on, depth=40): return {"on": on, "auto": True, "depth": depth} if on else {"on": False}
def N(bg, imp): return {"on": bg + imp > 0, "background": bg, "impact": imp}
def A(mode, s): return {"on": True, "mode": mode, "strength": s}
MICS = [
 ("s_daily", "كل يوم", "Every day", "صوت نظيف وطبيعي، ويشيل ضربات الطاولة", "Clean and natural, without desk knocks", A("ultra", 95), G(False), N(0, 80), C(amount=35), "m_natural"),
 ("s_keys", "كيبورد ميكانيكي", "Mechanical keyboard", "يشيل الكيبورد والماوس والطاولة حتى وأنت تتكلم", "Takes out keys, mouse and desk, also while you talk", A("ultra", 100), G(True, 35), N(0, 100), C(amount=40), "m_clear"),
 ("s_fan", "مكيّف ومراوح", "Air conditioner and fans", "يشيل الونّة الثابتة", "Takes out the steady hum", A("ultra", 100), G(False), N(35, 60), C(amount=40), "m_natural"),
 ("s_crowd", "ناس وتلفزيون حواليك", "People and TV around you", "أقوى عزل، تكلم قريب من المايك", "Strongest isolation, speak close to the microphone", A("ultra", 100), G(True, 50), N(20, 80), C(amount=30), "m_clear"),
 ("s_stream", "ستريمر", "Streamer", "صوت مذيع ممتلئ وثابت", "A full, steady radio voice", A("ultra", 95), G(True, 20), N(0, 80), C(amount=65), "m_broadcast"),
 ("s_light", "جهاز ضعيف", "Slow computer", "عزل خفيف ما ياخذ شي من المعالج", "Light isolation that costs next to nothing", A("light", 95), G(True, 25), N(0, 100), C(amount=35), "m_natural"),
]

def coefs(k, f, g, q):
    w = 2 * math.pi * f / 48000; s, c = math.sin(w), math.cos(w); al = s / (2 * q); A = 10 ** (g / 40); r = 2 * math.sqrt(A) * al
    if k == "ls": return (A*((A+1)-(A-1)*c+r), 2*A*((A-1)-(A+1)*c), A*((A+1)-(A-1)*c-r)), ((A+1)+(A-1)*c+r, -2*((A-1)+(A+1)*c), (A+1)+(A-1)*c-r)
    if k == "hs": return (A*((A+1)+(A-1)*c+r), -2*A*((A-1)+(A+1)*c), A*((A+1)+(A-1)*c-r)), ((A+1)-(A-1)*c+r, 2*((A-1)-(A+1)*c), (A+1)-(A-1)*c-r)
    if k == "hp": return ((1+c)/2, -(1+c), (1+c)/2), (1+al, -2*c, 1-al)
    if k == "lp": return ((1-c)/2, 1-c, (1-c)/2), (1+al, -2*c, 1-al)
    return (1+al*A, -2*c, 1-al*A), (1+al/A, -2*c, 1-al/A)
def power(ba, f):
    z = cmath.exp(-2j * math.pi * f / 48000)
    return abs(sum(b * z**i for i, b in enumerate(ba[0])) / sum(a * z**i for i, a in enumerate(ba[1]))) ** 2
KW = [((1.53512485958697, -2.69169618940638, 1.19839281085285), (1, -1.69065929318241, .73248077421585)), ((1, -2, 1), (1, -1.99004745483398, .99007225036621))]
# long-term speech spectrum in third-octave levels (Byrne et al. 1994, rounded); games and music: pink
LT = {63: 38, 80: 43, 100: 54, 125: 58, 160: 59, 200: 60, 250: 61, 315: 61, 400: 61, 500: 62, 630: 60, 800: 56, 1000: 54, 1250: 53, 1600: 52, 2000: 49, 2500: 48, 3150: 47, 4000: 46, 5000: 44, 6300: 45, 8000: 45, 10000: 43, 12500: 40, 16000: 38}
def loud(bands, speech):
    a = b = 0
    for f, l in LT.items():
        w = 10 ** (l / 10) if speech else 1.0
        for k in KW: w *= power(k, f)
        h = 1.0
        for x in bands: h *= power(coefs(*x), f)
        a += w * h; b += w
    return 10 * math.log10(a / b)

eq = [{"id": "flat", "for": ["mic", "game", "chat", "media", "aux"], "ar": "طبيعي", "en": "Flat", "pre": 0, "bands": None}]
for i, w, ar, en, src in P:
    b = [(t[0], *map(float, t[1:])) for t in (x.split() for x in src.split(","))]
    assert len(b) <= 10, i
    pre = round(-loud(b, w[0] in ("mic", "chat")), 1)
    out = [{"kind": KIND[k], "freq": f, "gain": g, "q": q, "on": True} for k, f, g, q in b]
    # the remaining points wait at zero, spread out, ready to be dragged
    spare = [f for f in (60, 150, 400, 1000, 2000, 6000, 9000, 14000, 700, 250) if all(abs(math.log2(f / x["freq"])) > .45 for x in out)]
    while len(out) < 10: out.append({"kind": "peak", "freq": spare.pop(0) if spare else 1000, "gain": 0, "q": 1.0, "on": True})
    eq.append({"id": i, "for": w, "ar": ar, "en": en, "pre": pre, "bands": sorted(out, key=lambda x: x["freq"])})
    print(f"{i:12} pre {pre:+.1f}")
mic = [{"id": i, "ar": ar, "en": en, "ar_note": an, "en_note": n, "ai": a, "gate": g, "nr": r, "comp": c, "eq": e} for i, ar, en, an, n, a, g, r, c, e in MICS]
mic.append({"id": "s_off", "ar": "بدون أي معالجة", "en": "No processing", "ar_note": "المايك خام", "en_note": "The raw microphone", "ai": {"on": False}, "gate": {"on": False}, "nr": {"on": False}, "comp": {"on": False}, "eq": "flat"})
p = pathlib.Path(__file__).parent.parent / "app/src/presets.json"
p.write_text("{\n\"eq\": [\n" + ",\n".join(json.dumps(x, ensure_ascii=False) for x in eq) + "\n],\n\"mic\": [\n" + ",\n".join(json.dumps(x, ensure_ascii=False) for x in mic) + "\n]\n}\n", encoding="utf-8")
print(len(eq), "equaliser presets,", len(mic), "setups")
