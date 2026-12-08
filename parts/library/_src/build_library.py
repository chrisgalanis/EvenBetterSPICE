"""Generates parts/library/*.bspart from well-known datasheet values.

Run:  python parts/library/_src/build_library.py
Values are SI. Anything taken from memory of a typical datasheet without a page check, read
from a curve by eye, or estimated is marked "unverified": true. Page numbers refer to the
manufacturer datasheet revision named in provenance and are omitted when not checked.
"""
import json
import os
import re

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
TPL = os.path.join(OUT, "..", "templates")


def load_templates():
    units = {}
    for fn in [f for f in os.listdir(TPL)] + ["ext/" + f for f in os.listdir(os.path.join(TPL, "ext")) if f in ("pptc.json",)]:
        if fn.endswith(".json") and fn != "index.json":
            t = json.load(open(os.path.join(TPL, fn), encoding="utf-8"))
            sec = {"Thermal": "thermal", "Noise and ripple": "noise", "Package": "package"}
            units[t["kind"]] = {f["key"]: (f["unit"], sec.get(f["group"], "electrical")) for f in t["fields"]}
    return units


UNITS = load_templates()


def q(mn=None, typ=None, mx=None, cond=None, src=None, unv=False, note=None):
    d = {}
    if mn is not None:
        d["min"] = mn
    if typ is not None:
        d["typ"] = typ
    if mx is not None:
        d["max"] = mx
    if cond:
        d["conditions"] = cond
    if src:
        d["source"] = src
    if unv:
        d["unverified"] = True
    if note:
        d["note"] = note
    return d


def part(fname, kind, identity, package, values, curves=None, live=None, datasheet=None, notes=None,
         symbol=None, author="BetterSPICE AG5 (from published datasheet values)", created="2026-10-18T06:00:00Z"):
    doc = {"bspart": "1.0", "kind": kind, "identity": identity, "package": package}
    secs = {"electrical": {}, "noise": {}, "thermal": {}}
    for key, val in values.items():
        unit, sec = UNITS[kind][key]
        val = dict(val)
        val = {**{k: v for k, v in val.items() if k in ("min", "typ", "max")}, "unit": unit,
               **{k: v for k, v in val.items() if k not in ("min", "typ", "max")}}
        if sec == "package":
            doc["package"].setdefault("fields", {})[key] = val
        else:
            secs[sec][key] = val
    for s in ("electrical", "noise", "thermal"):
        if secs[s]:
            doc[s] = secs[s]
    if curves:
        doc["curves"] = curves
    if live:
        doc["model"] = {"live": live}
    prov = {"author": author, "created": created,
            "tool": "parts/library/_src/build_library.py"}
    if datasheet:
        prov["datasheet"] = datasheet
    if notes:
        prov["notes"] = notes
    doc["provenance"] = prov
    if symbol:
        doc["symbol"] = symbol
    path = os.path.join(OUT, fname + ".bspart")
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(dumps(doc))
    return fname


def dumps(obj):
    atom = r'(?:-?[\d.eE+-]+|"[^"\n]*"|true|false|null)'
    pat = re.compile(r'\[\s*(' + atom + r'(?:,\s*' + atom + r')*)\s*\]')
    txt = json.dumps(obj, indent=2, ensure_ascii=False)
    txt = pat.sub(lambda m: "[" + ", ".join(x.strip() for x in re.split(r',\s*\n\s*', m.group(1))) + "]", txt)
    # keep small quantity objects on one line
    obj_pat = re.compile(r'\{\n\s*("(?:min|typ|max|unit|page|table|row|figure)"[^{}\[\]]*?)\n\s*\}')
    txt = obj_pat.sub(lambda m: "{ " + re.sub(r',\n\s*', ', ', m.group(1)) + " }", txt)
    return txt + "\n"


def pins(*spec):
    return [{"number": str(n), "name": name, "function": fn} for n, name, fn in spec]


def ds(url, rev=None):
    d = {"url": url}
    if rev:
        d["revision"] = rev
    return d


TA25 = {"ta": 25}
made = []

# ------------------------------------------------------------------ diodes
made.append(part("1n4148", "diode.rectifier",
    {"mpn": "1N4148", "manufacturer": "onsemi", "description": "Small-signal fast switching diode, 100 V, 200 mA",
     "aliases": ["1N4148TR", "1N914"], "tags": ["signal", "switching"]},
    {"name": "DO-35", "mounting": "tht", "pins": pins((1, "A", "anode"), (2, "K", "cathode"))},
    {"vf": q(typ=0.72, mx=1.0, cond={"if": 0.01, "ta": 25}, src={"table": "Electrical Characteristics", "row": "Forward Voltage"}),
     "vrrm": q(mx=100), "if_avg": q(mx=0.2), "ifsm": q(mx=4.0, cond={"t": 1e-6}, note="1 µs pulse; 1 A for 1 s"),
     "ir": q(mx=25e-9, cond={"vr": 20, "ta": 25}), "cj": q(typ=4e-12, cond={"vr": 0, "f": 1e6}, note="datasheet gives 4 pF max"),
     "trr": q(mx=4e-9, cond={"if": 0.01, "ir": 0.01}), "n_ideality": q(typ=1.752, unv=True, note="LTspice standard.dio fit"),
     "rs": q(typ=0.568, unv=True, note="LTspice standard.dio fit"),
     "theta_ja": q(typ=350, unv=True), "tj_max": q(mx=200), "pd_max": q(mx=0.5, cond=TA25), "pin_count": q(typ=2)},
    live={"device": "diode", "variant": "signal", "p": {"is": 2.52e-9, "n": 1.752, "rs": 0.568, "bv": 100, "cj0": 4e-12, "tt": 2e-8},
          "pins": {"anode": "1", "cathode": "2"}},
    datasheet=ds("https://www.onsemi.com/pdf/datasheet/1n914-d.pdf")))

made.append(part("1n4007", "diode.rectifier",
    {"mpn": "1N4007", "manufacturer": "Diodes Incorporated", "description": "General-purpose rectifier, 1000 V, 1 A",
     "aliases": ["1N4007-T", "1N4007G"], "tags": ["rectifier", "mains"]},
    {"name": "DO-41", "mounting": "tht", "pins": pins((1, "A", "anode"), (2, "K", "cathode"))},
    {"vf": q(mx=1.1, cond={"if": 1.0, "ta": 25}, src={"table": "Electrical Characteristics", "row": "Forward Voltage"}),
     "vrrm": q(mx=1000), "if_avg": q(mx=1.0), "ifsm": q(mx=30, note="8.3 ms half sine"),
     "ir": q(mx=5e-6, cond={"vr": 1000, "ta": 25}), "cj": q(typ=15e-12, cond={"vr": 4, "f": 1e6}),
     "trr": q(typ=2e-6, unv=True, note="not specified for standard recovery parts; typical measured value"),
     "n_ideality": q(typ=1.984, unv=True), "rs": q(typ=0.042, unv=True),
     "theta_ja": q(typ=100, unv=True), "tj_max": q(mx=150), "pin_count": q(typ=2)},
    live={"device": "diode", "variant": "rectifier", "p": {"is": 7.0e-9, "n": 1.984, "rs": 0.042, "bv": 1000, "cj0": 2.6e-11, "tt": 4.3e-6},
          "pins": {"anode": "1", "cathode": "2"}},
    datasheet=ds("https://www.diodes.com/assets/Datasheets/ds28002.pdf")))

made.append(part("1n5819", "diode.schottky",
    {"mpn": "1N5819", "manufacturer": "Vishay", "description": "Schottky barrier rectifier, 40 V, 1 A", "aliases": ["1N5819-E3/54"]},
    {"name": "DO-41", "mounting": "tht", "pins": pins((1, "A", "anode"), (2, "K", "cathode"))},
    {"vf": q(mx=0.6, cond={"if": 1.0, "ta": 25}), "vrrm": q(mx=40), "if_avg": q(mx=1.0), "ifsm": q(mx=25),
     "ir": q(mx=1e-3, cond={"vr": 40, "ta": 25}), "cj": q(typ=110e-12, cond={"vr": 4, "f": 1e6}, unv=True),
     "n_ideality": q(typ=1.0, unv=True), "rs": q(typ=0.05, unv=True),
     "theta_ja": q(typ=50, unv=True, note="lead length 9.5 mm"), "tj_max": q(mx=125), "pin_count": q(typ=2)},
    curves={"vf_vs_if": {"x": "i", "x_unit": "A", "y_unit": "V", "points": [[0.01, 0.22], [0.1, 0.3], [1.0, 0.45], [3.0, 0.6]],
                         "conditions": {"ta": 25}, "unverified": True}},
    datasheet=ds("https://www.vishay.com/docs/88525/1n5817.pdf")))

made.append(part("bzx84c5v1", "diode.zener",
    {"mpn": "BZX84-C5V1", "manufacturer": "Nexperia", "description": "Zener diode 5.1 V, 250 mW, SOT-23", "aliases": ["BZX84C5V1"]},
    {"name": "SOT-23", "mounting": "smd", "pins": pins((1, "A", "anode"), (2, "NC", "nc"), (3, "K", "cathode"))},
    {"vz": q(4.8, 5.1, 5.4, cond={"iz": 0.005}), "zzt": q(mx=60, cond={"iz": 0.005}), "zzk": q(mx=480, cond={"iz": 0.001}, unv=True),
     "ir": q(mx=2e-6, cond={"vr": 2.0}, unv=True), "vf": q(mx=0.9, cond={"if": 0.01}),
     "tc_vz": q(typ=-0.0008, unv=True, note="crosses zero near 5.1 V; datasheet range about -2.7..+1.2 mV/K"),
     "theta_ja": q(typ=500, unv=True), "tj_max": q(mx=150), "pd_max": q(mx=0.25, cond=TA25), "pin_count": q(typ=3)},
    datasheet=ds("https://assets.nexperia.com/documents/data-sheet/BZX84_SER.pdf")))

made.append(part("smbj5.0a", "diode.tvs",
    {"mpn": "SMBJ5.0A", "manufacturer": "Littelfuse", "description": "600 W unidirectional TVS, 5 V stand-off, SMB"},
    {"name": "SMB (DO-214AA)", "mounting": "smd", "pins": pins((1, "A", "anode"), (2, "K", "cathode"))},
    {"vrwm": q(mx=5.0), "vbr": q(6.40, None, 7.00, cond={"iz": 0.01}), "vc": q(mx=9.2, cond={"t": 1e-3}, note="10/1000 µs"),
     "ipp": q(mx=65.2), "ppp": q(mx=600), "ir": q(mx=800e-6, cond={"vr": 5.0}), "bidirectional": q(typ=0),
     "tj_max": q(mx=150), "pin_count": q(typ=2)},
    datasheet=ds("https://www.littelfuse.com/assetdocs/tvs-diodes-smbj-datasheet")))

made.append(part("led-red-5mm", "diode.led",
    {"mpn": "WP7113ID", "manufacturer": "Kingbright", "description": "5 mm red LED, 625 nm", "color": "red"},
    {"name": "T-1 3/4 (5 mm)", "mounting": "tht", "pins": pins((1, "A", "anode"), (2, "K", "cathode"))},
    {"vf": q(None, 2.0, 2.5, cond={"if": 0.02}), "if_max": q(mx=0.03), "ifp": q(mx=0.16, note="1/10 duty, 0.1 ms"), "vr_max": q(mx=5),
     "wavelength": q(typ=625e-9), "luminous_intensity": q(typ=0.2, unv=True), "viewing_angle": q(typ=30, unv=True),
     "n_ideality": q(typ=1.9, unv=True), "rs": q(typ=2.0, unv=True), "pin_count": q(typ=2)},
    datasheet=ds("https://www.kingbrightusa.com/images/catalog/SPEC/WP7113ID.pdf")))

# ------------------------------------------------------------------ BJTs
made.append(part("2n3904", "transistor.npn",
    {"mpn": "2N3904", "manufacturer": "onsemi", "description": "General-purpose NPN, 40 V, 200 mA", "aliases": ["2N3904BU", "MMBT3904"]},
    {"name": "TO-92", "mounting": "tht", "pins": pins((1, "E", "e"), (2, "B", "b"), (3, "C", "c"))},
    {"hfe": q(100, None, 300, cond={"ic": 0.01, "vce": 1.0}, src={"table": "ON Characteristics", "row": "DC Current Gain"}),
     "vceo": q(mx=40), "ic_max": q(mx=0.2), "vce_sat": q(mx=0.2, cond={"ic": 0.01, "ib": 0.001}),
     "vbe": q(0.65, None, 0.85, cond={"ic": 0.01, "vce": 1.0}, note="V_BE(sat) at I_B = 1 mA"),
     "ft": q(300e6), "cob": q(mx=4e-12), "cib": q(mx=8e-12), "vaf": q(typ=74, unv=True, note="common SPICE model value"),
     "t_on": q(mx=70e-9), "t_off": q(mx=250e-9),
     "theta_ja": q(typ=200), "theta_jc": q(typ=83.3), "tj_max": q(mx=150), "pd_max": q(mx=0.625, cond=TA25), "pin_count": q(typ=3)},
    live={"device": "npn", "p": {"is": 6.734e-15, "bf": 200, "br": 0.7371, "vaf": 74, "cje": 4.5e-12, "cjc": 3.6e-12},
          "pins": {"c": "3", "b": "2", "e": "1"}},
    datasheet=ds("https://www.onsemi.com/pdf/datasheet/2n3903-d.pdf")))

made.append(part("2n3906", "transistor.pnp",
    {"mpn": "2N3906", "manufacturer": "onsemi", "description": "General-purpose PNP, 40 V, 200 mA", "aliases": ["2N3906BU", "MMBT3906"]},
    {"name": "TO-92", "mounting": "tht", "pins": pins((1, "E", "e"), (2, "B", "b"), (3, "C", "c"))},
    {"hfe": q(100, None, 300, cond={"ic": -0.01, "vce": -1.0}), "vceo": q(mx=40), "ic_max": q(mx=0.2),
     "vce_sat": q(mx=0.25, cond={"ic": -0.01, "ib": -0.001}), "vbe": q(0.65, None, 0.85, cond={"ic": -0.01, "vce": -1.0}),
     "ft": q(250e6), "cob": q(mx=4.5e-12), "cib": q(mx=10e-12), "vaf": q(typ=18.7, unv=True, note="common SPICE model value"),
     "t_on": q(mx=70e-9), "t_off": q(mx=300e-9),
     "theta_ja": q(typ=200), "theta_jc": q(typ=83.3), "tj_max": q(mx=150), "pd_max": q(mx=0.625, cond=TA25), "pin_count": q(typ=3)},
    live={"device": "pnp", "p": {"is": 1.41e-15, "bf": 180, "br": 4.977, "vaf": 18.7, "cje": 8.06e-12, "cjc": 4.95e-12},
          "pins": {"c": "3", "b": "2", "e": "1"}},
    datasheet=ds("https://www.onsemi.com/pdf/datasheet/2n3906-d.pdf")))

made.append(part("bc547b", "transistor.npn",
    {"mpn": "BC547B", "manufacturer": "onsemi", "description": "Low-noise NPN, 45 V, 100 mA, gain group B", "aliases": ["BC547BTA"]},
    {"name": "TO-92", "mounting": "tht", "pins": pins((1, "C", "c"), (2, "B", "b"), (3, "E", "e"))},
    {"hfe": q(200, 290, 450, cond={"ic": 0.002, "vce": 5.0}), "vceo": q(mx=45), "ic_max": q(mx=0.1),
     "vce_sat": q(None, 0.09, 0.25, cond={"ic": 0.01, "ib": 0.0005}), "vbe": q(0.58, 0.66, 0.70, cond={"ic": 0.002, "vce": 5.0}),
     "ft": q(None, 300e6), "cob": q(typ=3.5e-12, unv=True), "cib": q(typ=9e-12, unv=True), "vaf": q(typ=63, unv=True),
     "theta_ja": q(typ=200, unv=True), "tj_max": q(mx=150), "pd_max": q(mx=0.625, cond=TA25, unv=True), "pin_count": q(typ=3)},
    datasheet=ds("https://www.onsemi.com/pdf/datasheet/bc546-d.pdf")))

# ------------------------------------------------------------------ MOSFETs
made.append(part("irlz44n", "transistor.nmos",
    {"mpn": "IRLZ44NPBF", "manufacturer": "Infineon (International Rectifier)", "family": "IRLZ44N",
     "description": "Logic-level N-channel power MOSFET, 55 V, 47 A, 22 mΩ", "aliases": ["IRLZ44N"]},
    {"name": "TO-220AB", "mounting": "tht", "pins": pins((1, "G", "g"), (2, "D", "d"), (3, "S", "s"), ("tab", "D", "d"))},
    {"vds_max": q(mx=55), "id_max": q(mx=47, note="T_C = 25 °C"), "vgs_th": q(1.0, None, 2.0, cond={"id": 250e-6}),
     "rds_on": q(mx=0.025, cond={"vgs": 5.0, "id": 25}, note="0.022 Ω at V_GS = 10 V, 0.035 Ω at 4 V"),
     "vgs_max": q(mx=16), "ciss": q(typ=1700e-12, cond={"vds": 25}), "coss": q(typ=400e-12), "crss": q(typ=150e-12),
     "qg": q(mx=48e-9, cond={"vgs": 5.0, "vds": 44}), "gfs": q(21), "vsd": q(mx=1.3, cond={"if": 25}), "trr": q(typ=80e-9),
     "theta_ja": q(typ=62), "theta_jc": q(typ=1.4), "tj_max": q(mx=175), "pd_max": q(mx=110, note="T_C = 25 °C"), "pin_count": q(typ=3)},
    curves={"rds_vs_vgs": {"x": "v", "x_unit": "V", "y_unit": "Ohm", "points": [[3, 0.06], [4, 0.035], [5, 0.025], [10, 0.022]], "unverified": True}},
    datasheet=ds("https://www.infineon.com/dgdl/irlz44npbf.pdf")))

made.append(part("bss138", "transistor.nmos",
    {"mpn": "BSS138", "manufacturer": "onsemi", "description": "Small-signal N-channel MOSFET, 50 V, 220 mA, logic level"},
    {"name": "SOT-23", "mounting": "smd", "pins": pins((1, "G", "g"), (2, "S", "s"), (3, "D", "d"))},
    {"vds_max": q(mx=50), "id_max": q(mx=0.22), "vgs_th": q(0.8, 1.3, 1.5, cond={"id": 1e-3}),
     "rds_on": q(None, 0.7, 3.5, cond={"vgs": 10.0, "id": 0.22}, note="1.0 Ω typ / 6.0 Ω max at V_GS = 4.5 V"),
     "vgs_max": q(mx=20), "ciss": q(typ=27e-12), "coss": q(typ=13e-12), "crss": q(typ=6e-12),
     "theta_ja": q(typ=350), "tj_max": q(mx=150), "pd_max": q(mx=0.36, cond=TA25), "pin_count": q(typ=3)},
    datasheet=ds("https://www.onsemi.com/pdf/datasheet/bss138-d.pdf")))

made.append(part("ao3401", "transistor.pmos",
    {"mpn": "AO3401A", "manufacturer": "Alpha & Omega Semiconductor", "family": "AO3401",
     "description": "P-channel MOSFET, -30 V, -4 A, SOT-23", "aliases": ["AO3401"]},
    {"name": "SOT-23", "mounting": "smd", "pins": pins((1, "G", "g"), (2, "S", "s"), (3, "D", "d"))},
    {"vds_max": q(mx=30), "id_max": q(mx=4.0), "vgs_th": q(0.5, 0.9, 1.3, cond={"id": -250e-6}),
     "rds_on": q(None, 0.044, 0.060, cond={"vgs": -4.5, "id": -4.0}, unv=True, note="about 50 mΩ max at -10 V, 85 mΩ max at -2.5 V"),
     "vgs_max": q(mx=12), "ciss": q(typ=645e-12, unv=True), "coss": q(typ=80e-12, unv=True), "crss": q(typ=60e-12, unv=True),
     "qg": q(typ=7e-9, unv=True), "theta_ja": q(typ=90, unv=True), "tj_max": q(mx=150), "pd_max": q(mx=1.4, cond=TA25, unv=True),
     "pin_count": q(typ=3)},
    datasheet=ds("https://www.aosmd.com/res/datasheets/AO3401A.pdf")))

# ------------------------------------------------------------------ op-amps / comparators
made.append(part("lm358", "analog.opamp",
    {"mpn": "LM358", "manufacturer": "Texas Instruments", "description": "Dual low-power op-amp, single supply 3 V to 32 V",
     "aliases": ["LM358DR", "LM358P"]},
    {"name": "SOIC-8", "mounting": "smd", "pins": pins((1, "OUT1", "out"), (2, "IN1-", "in-"), (3, "IN1+", "in+"), (4, "GND", "v-"),
                                                       (5, "IN2+", "other"), (6, "IN2-", "other"), (7, "OUT2", "other"), (8, "V+", "v+"))},
    {"vs": q(3, None, 32), "avol": q(88, 100, cond={"rl": 2000, "vs": 15}, note="25 V/mV min, 100 V/mV typ"),
     "gbw": q(typ=0.7e6, unv=True, note="0.7 MHz (LM358), 1.2 MHz for LM358B"), "slew": q(typ=0.3e6),
     "vos": q(None, 2e-3, 7e-3), "ib": q(None, 20e-9, 250e-9), "ios": q(None, 2e-9, 50e-9),
     "iq": q(None, 0.35e-3, 0.6e-3, note="0.7 mA typ for both amplifiers at V+ = 5 V"),
     "vout_swing_headroom": q(typ=1.5, note="V_OH ≈ V+ − 1.5 V; output swings to ground"),
     "vicm_headroom": q(typ=1.5), "rout": q(typ=50, unv=True), "isc": q(typ=0.04),
     "en": q(typ=40e-9, cond={"f": 1000}), "cmrr": q(65, 80), "psrr": q(65, 100),
     "theta_ja": q(typ=120, unv=True), "tj_max": q(mx=150), "pin_count": q(typ=8)},
    live={"device": "opamp", "variant": "5pin", "p": {"gain": 1e5, "gbw": 0.7e6, "slew": 0.3e6, "vos": 0.002, "rail": 1.5, "iq": 0.35e-3, "rout": 50},
          "pins": {"in+": "3", "in-": "2", "out": "1", "v+": "8", "v-": "4"}},
    datasheet=ds("https://www.ti.com/lit/ds/symlink/lm358.pdf")))

made.append(part("tl072", "analog.opamp",
    {"mpn": "TL072", "manufacturer": "Texas Instruments", "description": "Dual low-noise JFET-input op-amp", "aliases": ["TL072CP", "TL072CDR"]},
    {"name": "SOIC-8", "mounting": "smd", "pins": pins((1, "OUT1", "out"), (2, "IN1-", "in-"), (3, "IN1+", "in+"), (4, "V-", "v-"),
                                                       (5, "IN2+", "other"), (6, "IN2-", "other"), (7, "OUT2", "other"), (8, "V+", "v+"))},
    {"vs": q(10, None, 36), "avol": q(88, 106, cond={"rl": 2000, "vs": 30}, note="25 V/mV min, 200 V/mV typ"),
     "gbw": q(typ=3e6), "slew": q(8e6, 13e6), "vos": q(None, 3e-3, 10e-3), "ib": q(None, 65e-12, 200e-12), "ios": q(None, 5e-12, 100e-12),
     "iq": q(None, 1.4e-3, 2.5e-3), "vout_swing_headroom": q(typ=1.5, cond={"rl": 10000}), "vicm_headroom": q(typ=0.5, unv=True),
     "rout": q(typ=100, unv=True), "isc": q(typ=0.04, unv=True), "en": q(typ=18e-9, cond={"f": 1000}), "in_noise": q(typ=0.01e-12),
     "cmrr": q(70, 86), "psrr": q(70, 86), "phase_margin": q(typ=56, unv=True),
     "theta_ja": q(typ=120, unv=True), "tj_max": q(mx=150), "pin_count": q(typ=8)},
    datasheet=ds("https://www.ti.com/lit/ds/symlink/tl072.pdf")))

made.append(part("lm393", "analog.comparator",
    {"mpn": "LM393", "manufacturer": "Texas Instruments", "description": "Dual open-collector comparator, 2 V to 36 V", "aliases": ["LM393DR", "LM393P"]},
    {"name": "SOIC-8", "mounting": "smd", "pins": pins((1, "OUT1", "out"), (2, "IN1-", "in-"), (3, "IN1+", "in+"), (4, "GND", "v-"),
                                                       (5, "IN2+", "other"), (6, "IN2-", "other"), (7, "OUT2", "other"), (8, "VCC", "v+"))},
    {"vs": q(2, None, 36), "tpd": q(typ=1.3e-6, cond={"rl": 5100}, note="100 mV step, 5 mV overdrive; 0.3 µs with TTL-level drive"),
     "hyst": q(typ=0), "output_type": q(typ=1), "vos": q(None, 2e-3, 5e-3), "ib": q(None, 25e-9, 250e-9),
     "iq": q(None, 0.225e-3, 0.5e-3, note="0.45 mA typ for both comparators"), "isink": q(6e-3, unv=True),
     "vol": q(None, 0.15, 0.4, cond={"iout": 0.004}), "theta_ja": q(typ=120, unv=True), "tj_max": q(mx=150), "pin_count": q(typ=8)},
    datasheet=ds("https://www.ti.com/lit/ds/symlink/lm393.pdf")))

# ------------------------------------------------------------------ regulators / references / timers
made.append(part("ap2112k-3.3", "regulator.ldo",
    {"mpn": "AP2112K-3.3TRG1", "manufacturer": "Diodes Incorporated", "family": "AP2112", "description": "600 mA CMOS LDO, 3.3 V, SOT-23-5"},
    {"name": "SOT-23-5", "mounting": "smd", "pins": pins((1, "VIN", "in"), (2, "GND", "gnd"), (3, "EN", "en"), (4, "NC", "nc"), (5, "VOUT", "out"))},
    {"vout": q(3.25, 3.30, 3.35, cond={"iout": 0.01}, src={"page": 4, "table": "Electrical Characteristics", "row": "Output Voltage"}),
     "vdo": q(None, 0.25, 0.4, cond={"iout": 0.6}, src={"page": 4, "row": "Dropout Voltage"}),
     "iout_max": q(mx=0.6, src={"page": 3, "table": "Recommended Operating Conditions"}),
     "ilim": q(0.65, 0.75, unv=True), "iq": q(None, 55e-6, 80e-6, src={"page": 4, "row": "Quiescent Current"}),
     "vin": q(2.5, None, 6.0, src={"page": 3}), "line_reg": q(None, 0.02, 0.2), "load_reg": q(None, 0.2, 1.0),
     "psrr": q(typ=65, cond={"f": 1000}, src={"page": 8, "figure": "PSRR vs Frequency"}),
     "noise": q(typ=50e-6, cond={"bw": 1e5}), "cout_min": q(1e-6, src={"page": 10}),
     "theta_ja": q(typ=250, unv=True), "tj_max": q(mx=150, unv=True), "pin_count": q(typ=5)},
    curves={"psrr": {"x": "f", "x_unit": "Hz", "y_unit": "dB", "points": [[100, 68], [1000, 65], [10000, 52], [100000, 35]], "unverified": True}},
    datasheet=ds("https://www.diodes.com/assets/Datasheets/AP2112.pdf")))

made.append(part("lm7805", "regulator.ldo",
    {"mpn": "L7805CV", "manufacturer": "STMicroelectronics", "family": "L78", "description": "Fixed 5 V linear regulator, 1.5 A, TO-220 (standard, not low-dropout)",
     "aliases": ["LM7805", "MC7805", "LM340T-5.0"]},
    {"name": "TO-220", "mounting": "tht", "pins": pins((1, "IN", "in"), (2, "GND", "gnd"), (3, "OUT", "out"), ("tab", "GND", "gnd"))},
    {"vout": q(4.8, 5.0, 5.2, cond={"iout": 0.5, "vin": 10}), "vdo": q(typ=2.0, cond={"iout": 1.0}),
     "iout_max": q(mx=1.5), "ilim": q(typ=2.2, note="peak output current"), "iq": q(None, 4.3e-3, 8e-3, unv=True),
     "vin": q(7, None, 35), "line_reg": q(None, 0.0033, 0.11, unv=True, note="3 mV typ over 7 to 25 V"),
     "load_reg": q(None, 0.3, 2.0, unv=True), "psrr": q(62, 73, cond={"f": 120}, unv=True), "noise": q(typ=40e-6, cond={"bw": 1e5}),
     "cout_min": q(0.0, note="0.1 µF recommended for transient response, not required for stability"),
     "theta_ja": q(typ=50), "theta_jc": q(typ=5), "tj_max": q(mx=150), "pin_count": q(typ=3)},
    datasheet=ds("https://www.st.com/resource/en/datasheet/l78.pdf")))

made.append(part("tl431", "analog.reference",
    {"mpn": "TL431", "manufacturer": "Texas Instruments", "description": "Adjustable precision shunt regulator, 2.495 V reference",
     "topology": "shunt", "aliases": ["TL431CLP", "TL431ACLP"]},
    {"name": "TO-92", "mounting": "tht", "pins": pins((1, "REF", "ref"), (2, "ANODE", "anode"), (3, "CATHODE", "cathode"))},
    {"vref": q(2.44, 2.495, 2.55, cond={"iz": 0.01}), "zout": q(None, 0.2, 0.5), "ik_min": q(mx=1e-3, note="0.4 mA typ"),
     "ik_max": q(mx=0.1), "vka_max": q(mx=36), "iref": q(None, 2e-6, 4e-6), "tc": q(typ=30, unv=True, note="from 4.5 mV typ deviation over 0..70 °C"),
     "theta_ja": q(typ=140, unv=True), "tj_max": q(mx=150), "pin_count": q(typ=3)},
    datasheet=ds("https://www.ti.com/lit/ds/symlink/tl431.pdf")))

made.append(part("ne555", "analog.timer555",
    {"mpn": "NE555", "manufacturer": "Texas Instruments", "description": "Bipolar precision timer", "aliases": ["NE555P", "NE555DR", "LM555"]},
    {"name": "PDIP-8", "mounting": "tht", "pins": pins((1, "GND", "gnd"), (2, "TRIG", "trig"), (3, "OUT", "out"), (4, "RESET", "reset"),
                                                       (5, "CONT", "ctrl"), (6, "THRES", "thr"), (7, "DISCH", "dis"), (8, "VCC", "vcc"))},
    {"vcc": q(4.5, None, 16), "icc": q(None, 3e-3, 6e-3, note="V_CC = 5 V, output low; 10 mA typ at 15 V"),
     "vth_frac": q(typ=0.667), "vtrig_frac": q(typ=0.333), "voh_drop": q(typ=1.7, cond={"iout": -0.1}),
     "vol": q(None, 0.1, 0.25, cond={"iout": 0.01}), "io_max": q(mx=0.2), "tr": q(typ=100e-9),
     "fmax": q(typ=500e3, unv=True), "timing_error": q(None, 1.0, 3.0, note="monostable, R_A = 2 kΩ..100 kΩ"),
     "theta_ja": q(typ=85, unv=True), "tj_max": q(mx=150), "pin_count": q(typ=8)},
    datasheet=ds("https://www.ti.com/lit/ds/symlink/ne555.pdf")))

made.append(part("mp1584-module", "regulator.buck",
    {"mpn": "MP1584EN module (3 A mini buck)", "manufacturer": "generic (MPS MP1584EN inside)", "family": "MP1584",
     "description": "Adjustable step-down module, 4.5 V to 28 V in, set to 5 V", "tags": ["module", "buck"]},
    {"name": "22 x 17 mm module", "mounting": "module", "pins": pins((1, "IN+", "in"), (2, "IN-", "gnd"), (3, "OUT+", "out"), (4, "OUT-", "gnd"))},
    {"vin": q(4.5, None, 28), "vout": q(4.9, 5.0, 5.1, note="trimmer setting; V_FB = 0.8 V"),
     "iout_max": q(mx=3.0, unv=True, note="IC rating; small modules overheat above about 1.8 A continuous"),
     "eff": q(typ=0.9, cond={"vin": 12, "iout": 1.0}, unv=True), "fsw": q(typ=1.0e6, unv=True, note="set by the module's R_FREQ; MP1584 range 100 kHz to 1.5 MHz"),
     "vripple": q(typ=0.03, unv=True), "ilim": q(typ=4.0, unv=True), "iq": q(typ=100e-6), "t_ss": q(typ=1e-3, unv=True),
     "l_value": q(typ=4.7e-6, unv=True), "theta_ja": q(typ=90, unv=True), "tj_max": q(mx=150), "pin_count": q(typ=4)},
    datasheet=ds("https://www.monolithicpower.com/en/documents/download/productDocument/MP1584.pdf")))

# ------------------------------------------------------------------ passives
made.append(part("rc0603fr-0710kl", "passive.resistor",
    {"mpn": "RC0603FR-0710KL", "manufacturer": "YAGEO", "family": "RC_L", "description": "Thick-film chip resistor 10 kΩ 1 % 0603"},
    {"name": "0603 (1608 metric)", "mounting": "smd", "pins": pins((1, "1", "a"), (2, "2", "b"))},
    {"resistance": q(typ=10000), "tolerance": q(typ=1), "power_rating": q(mx=0.1), "max_voltage": q(mx=75), "tcr": q(-100, None, 100),
     "pin_count": q(typ=2)},
    datasheet=ds("https://www.yageo.com/upload/media/product/products/datasheet/rchip/PYu-RC_Group_51_RoHS_L_12.pdf")))

made.append(part("eeu-fr1e101", "passive.capacitor",
    {"mpn": "EEU-FR1E101", "manufacturer": "Panasonic", "family": "FR", "description": "Aluminium electrolytic 100 µF 25 V, low ESR, 105 °C"},
    {"name": "Radial 6.3 x 11.2 mm", "mounting": "tht", "pins": pins((1, "+", "a"), (2, "-", "b"))},
    {"capacitance": q(80e-6, 100e-6, 120e-6, cond={"f": 120}), "tolerance": q(typ=20), "rated_voltage": q(mx=25),
     "esr": q(mx=0.30, cond={"f": 100e3, "ta": 20}, unv=True, note="impedance at 100 kHz, 20 °C"),
     "ripple_current": q(mx=0.455, cond={"f": 100e3, "ta": 105}, unv=True), "leakage": q(mx=3e-6, note="0.01 CV or 3 µA after 2 min"),
     "dissipation_factor": q(mx=0.14), "lifetime": q(2000, unv=True), "pin_count": q(typ=2)},
    datasheet=ds("https://industrial.panasonic.com/cdbs/www-data/pdf/RDF0000/ABA0000C1209.pdf")))

made.append(part("srr1260-100m", "passive.inductor",
    {"mpn": "SRR1260-100M", "manufacturer": "Bourns", "family": "SRR1260", "description": "Shielded SMD power inductor 10 µH"},
    {"name": "12.5 x 12.5 x 6 mm", "mounting": "smd", "pins": pins((1, "1", "a"), (2, "2", "b"))},
    {"inductance": q(8e-6, 10e-6, 12e-6, cond={"f": 100e3}), "tolerance": q(typ=20), "dcr": q(mx=0.020, unv=True),
     "isat": q(typ=6.5, unv=True), "irms": q(mx=5.5, unv=True), "srf": q(typ=25e6, unv=True), "shielded": q(typ=1), "pin_count": q(typ=2)},
    datasheet=ds("https://www.bourns.com/docs/Product-Datasheets/SRR1260.pdf")))

# ------------------------------------------------------------------ controllers and drivers (map to pwmctl / gatedrv)
U = True  # shorthand: unverified
made.append(part("uc3843", "controller.pwm",
    {"mpn": "UC3843", "manufacturer": "Texas Instruments", "family": "UC384x", "variant": "cmode",
     "description": "Current-mode PWM controller, 8.4 V / 7.6 V UVLO, up to 100 % duty", "aliases": ["UC3843BN", "UC3843AN", "UC2843"]},
    {"name": "PDIP-8", "mounting": "tht", "pins": pins((1, "COMP", "comp"), (2, "VFB", "fb"), (3, "ISENSE", "cs"), (4, "RT/CT", "rt"),
                                                       (5, "GND", "gnd"), (6, "OUTPUT", "gate"), (7, "VCC", "vin"), (8, "VREF", "other"))},
    {"vref": q(2.45, 2.5, 2.55, note="error-amp reference at VFB"), "fsw": q(typ=100e3, unv=U, note="set by RT/CT; f ≈ 1.72 / (RT·CT)"),
     "dmax": q(0.94, 0.96, unv=U), "ea_gain": q(65, 90), "ea_gbw": q(0.7e6, 1e6), "cs_limit": q(0.9, 1.0, 1.1), "cs_gain": q(2.85, 3.0, 3.15),
     "uvlo_on": q(7.8, 8.4, 9.0), "uvlo_off": q(7.0, 7.6, 8.2), "gate_source": q(typ=1.0, note="±1 A peak totem-pole output"),
     "gate_sink": q(typ=1.0), "vin": q(mx=30), "iq": q(None, 11e-3, 17e-3), "blanking": q(typ=0, unv=U, note="no internal LEB; add an RC filter on ISENSE"),
     "tj_max": q(mx=150), "pin_count": q(typ=8)},
    datasheet=ds("https://www.ti.com/lit/ds/symlink/uc3843.pdf")))

made.append(part("tl494", "controller.pwm",
    {"mpn": "TL494", "manufacturer": "Texas Instruments", "family": "TL494", "variant": "vmode",
     "description": "Voltage-mode PWM controller, two error amps, dead-time control, push-pull or single-ended", "aliases": ["TL494CN", "KA7500"]},
    {"name": "PDIP-16", "mounting": "tht", "pins": pins((1, "1IN+", "fb"), (2, "1IN-", "other"), (3, "FEEDBACK", "comp"), (4, "DTC", "other"),
                                                        (5, "CT", "rt"), (6, "RT", "rt"), (7, "GND", "gnd"), (8, "C1", "gate"), (9, "E1", "other"),
                                                        (10, "E2", "other"), (11, "C2", "other"), (12, "VCC", "vin"), (13, "OUTPUT CTRL", "other"),
                                                        (14, "REF", "other"), (15, "2IN-", "other"), (16, "2IN+", "other"))},
    {"vref": q(4.75, 5.0, 5.25, note="the error amps compare FB against a divided REF; 5 V reference output"),
     "fsw": q(typ=100e3, unv=U, note="f = 1.1 / (RT·CT) single-ended"), "dmax": q(typ=0.96, unv=U, note="0.45 per output in push-pull mode"),
     "ea_gain": q(70, 95), "ea_gbw": q(typ=0.8e6), "deadtime": q(typ=0.03 / 100e3, unv=U, note="3 % minimum dead time with DTC grounded"),
     "gate_source": q(typ=0.2, note="uncommitted output transistors, 200 mA"), "vin": q(7, None, 40), "iq": q(None, 6e-3, 10e-3, unv=U),
     "uvlo_on": q(typ=5.5, unv=U), "tj_max": q(mx=150), "pin_count": q(typ=16)},
    datasheet=ds("https://www.ti.com/lit/ds/symlink/tl494.pdf")))

made.append(part("sg3525", "controller.pwm",
    {"mpn": "SG3525A", "manufacturer": "STMicroelectronics", "family": "SG3525", "variant": "vmode",
     "description": "Regulating PWM controller, 5.1 V reference, soft-start, totem-pole push-pull outputs", "aliases": ["SG3525AN", "KA3525"]},
    {"name": "PDIP-16", "mounting": "tht", "pins": pins((1, "INV IN", "fb"), (2, "NI IN", "other"), (3, "SYNC", "other"), (4, "OSC OUT", "other"),
                                                        (5, "CT", "rt"), (6, "RT", "rt"), (7, "DISCHARGE", "other"), (8, "SOFT START", "ss"),
                                                        (9, "COMP", "comp"), (10, "SHUTDOWN", "en"), (11, "OUT A", "gate"), (12, "GND", "gnd"),
                                                        (13, "VC", "other"), (14, "OUT B", "other"), (15, "VCC", "vin"), (16, "VREF", "other"))},
    {"vref": q(5.0, 5.1, 5.2), "fsw": q(typ=100e3, unv=U, note="f = 1 / (CT·(0.7·RT + 3·RD))"), "dmax": q(typ=0.49, unv=U, note="per output (push-pull)"),
     "ea_gain": q(60, 75), "ea_gbw": q(1e6, 2e6), "ss_time": q(typ=10e-3, unv=U, note="50 µA into C_SS; 10 ms with about 1 µF"),
     "uvlo_on": q(typ=7.0, unv=U), "gate_source": q(typ=0.5, note="±500 mA peak, ±400 mA continuous per stage"), "gate_sink": q(typ=0.5),
     "vin": q(8, None, 35), "iq": q(None, 14e-3, 20e-3), "tj_max": q(mx=150), "pin_count": q(typ=16)},
    datasheet=ds("https://www.st.com/resource/en/datasheet/sg2525.pdf")))

made.append(part("tps40200", "controller.pwm",
    {"mpn": "TPS40200", "manufacturer": "Texas Instruments", "family": "TPS40200", "variant": "vmode",
     "description": "Wide-input (4.5 V to 52 V) non-synchronous buck controller driving a P-channel MOSFET"},
    {"name": "SOIC-8", "mounting": "smd", "pins": pins((1, "RC", "rt"), (2, "SS", "ss"), (3, "COMP", "comp"), (4, "FB", "fb"),
                                                       (5, "GND", "gnd"), (6, "ISNS", "cs"), (7, "GDRV", "gate"), (8, "VDD", "vin"))},
    {"vref": q(0.686, 0.7, 0.714, unv=U), "fsw": q(35e3, None, 500e3, unv=U, note="programmed with RC"), "dmax": q(typ=0.95, unv=U),
     "ea_gain": q(typ=80, unv=U), "ea_gbw": q(typ=1.5e6, unv=U), "cs_limit": q(typ=0.1, unv=U, note="current limit across RSENSE"),
     "ss_time": q(typ=5e-3, unv=U), "uvlo_on": q(typ=4.25, unv=U), "uvlo_off": q(typ=4.0, unv=U), "gate_source": q(typ=0.2, unv=U),
     "gate_sink": q(typ=0.2, unv=U), "vin": q(4.5, None, 52), "iq": q(typ=1.5e-3, unv=U), "tj_max": q(mx=150), "pin_count": q(typ=8)},
    datasheet=ds("https://www.ti.com/lit/ds/symlink/tps40200.pdf")))

made.append(part("lm5116", "controller.pwm",
    {"mpn": "LM5116", "manufacturer": "Texas Instruments", "family": "LM5116", "variant": "cmode",
     "description": "6 V to 100 V synchronous buck controller, emulated peak current mode"},
    {"name": "HTSSOP-20", "mounting": "smd", "pins": pins((1, "VIN", "vin"), (2, "UVLO", "en"), (3, "RT/SYNC", "rt"), (4, "EN", "en"),
                                                          (5, "RAMP", "other"), (6, "CS", "cs"), (7, "CSG", "other"), (8, "AGND", "gnd"),
                                                          (9, "SS", "ss"), (10, "FB", "fb"), (11, "COMP", "comp"), (12, "VOUT", "other"),
                                                          (13, "DEMB", "other"), (14, "VCCX", "other"), (15, "PGND", "gnd"), (16, "LO", "gate"),
                                                          (17, "VCC", "other"), (18, "SW", "other"), (19, "HO", "other"), (20, "HB", "other"))},
    {"vref": q(1.199, 1.215, 1.231), "fsw": q(50e3, None, 1e6, note="programmed with RT"), "dmax": q(typ=0.85, unv=U, note="limited by the forced off-time"),
     "ea_gain": q(typ=70, unv=U), "ea_gbw": q(typ=3e6, unv=U), "cs_limit": q(typ=0.12, unv=U), "ss_time": q(typ=5e-3, unv=U),
     "uvlo_on": q(typ=1.215, unv=U, note="UVLO pin threshold, divider from VIN"), "gate_source": q(typ=1.8, unv=U), "gate_sink": q(typ=3.5, unv=U),
     "deadtime": q(typ=80e-9, unv=U), "vin": q(6, None, 100), "iq": q(typ=4.5e-3, unv=U), "tj_max": q(mx=150), "pin_count": q(typ=20)},
    datasheet=ds("https://www.ti.com/lit/ds/symlink/lm5116.pdf")))

made.append(part("lt3757", "controller.pwm",
    {"mpn": "LT3757", "manufacturer": "Analog Devices (Linear Technology)", "family": "LT3757", "variant": "cmode",
     "description": "Boost / flyback / SEPIC / inverting current-mode controller, 2.9 V to 40 V input"},
    {"name": "MSOP-10E", "mounting": "smd", "pins": pins((1, "VC", "comp"), (2, "FBX", "fb"), (3, "SS", "ss"), (4, "RT", "rt"), (5, "SYNC", "other"),
                                                         (6, "SENSE", "cs"), (7, "GATE", "gate"), (8, "INTVCC", "other"), (9, "VIN", "vin"),
                                                         (10, "SHDN/UVLO", "en"), (11, "GND (EP)", "gnd"))},
    {"vref": q(1.569, 1.6, 1.631, note="FBX regulates at +1.6 V (boost) or −0.8 V (inverting)"), "fsw": q(100e3, None, 1e6),
     "dmax": q(typ=0.94, unv=U), "ea_gm": q(typ=230e-6, unv=U), "cs_limit": q(100e-3, 110e-3, 120e-3), "ss_time": q(typ=5e-3, unv=U),
     "uvlo_on": q(typ=1.22, unv=U, note="SHDN/UVLO pin threshold"), "gate_source": q(typ=1.0, unv=U), "gate_sink": q(typ=1.0, unv=U),
     "vin": q(2.9, None, 40), "iq": q(typ=1.8e-3, unv=U), "theta_ja": q(typ=40, unv=U), "tj_max": q(mx=125), "pin_count": q(typ=11)},
    datasheet=ds("https://www.analog.com/media/en/technical-documentation/data-sheets/3757fe.pdf")))

made.append(part("l6562", "controller.pwm",
    {"mpn": "L6562A", "manufacturer": "STMicroelectronics", "family": "L6562", "variant": "pfc_tm",
     "description": "Transition-mode PFC controller", "aliases": ["L6562", "L6562AD"]},
    {"name": "SO-8", "mounting": "smd", "pins": pins((1, "INV", "fb"), (2, "COMP", "comp"), (3, "MULT", "other"), (4, "CS", "cs"),
                                                     (5, "ZCD", "other"), (6, "GND", "gnd"), (7, "GD", "gate"), (8, "VCC", "vin"))},
    {"vref": q(2.465, 2.5, 2.535), "fsw": q(typ=60e3, unv=U, note="variable in transition mode; value at nominal line and load"),
     "dmax": q(typ=0.95, unv=U), "ea_gain": q(typ=80, unv=U), "cs_limit": q(1.6, 1.7, 1.8, unv=U),
     "uvlo_on": q(11.7, 12.5, 13.3), "uvlo_off": q(9.5, 10.0, 10.5), "gate_source": q(typ=0.6, unv=U), "gate_sink": q(typ=0.8, unv=U),
     "vin": q(10.3, None, 22), "iq": q(typ=2.5e-3, unv=U), "tj_max": q(mx=150), "pin_count": q(typ=8)},
    datasheet=ds("https://www.st.com/resource/en/datasheet/l6562a.pdf")))

made.append(part("ir2110", "driver.gate",
    {"mpn": "IR2110", "manufacturer": "Infineon (International Rectifier)", "family": "IR2110", "variant": "half_bridge",
     "description": "500 V high- and low-side driver, 2 A source / sink", "aliases": ["IR2110PBF", "IR2113"]},
    {"name": "PDIP-14", "mounting": "tht", "pins": pins((1, "LO", "lo"), (2, "COM", "gnd"), (3, "VCC", "vdd"), (4, "NC", "nc"), (5, "VS", "hs"),
                                                        (6, "VB", "vb"), (7, "HO", "ho"), (8, "NC", "nc"), (9, "VDD", "other"), (10, "HIN", "hin"),
                                                        (11, "SD", "other"), (12, "LIN", "lin"), (13, "VSS", "other"), (14, "NC", "nc"))},
    {"vdd": q(10, None, 20), "vdd_uvlo": q(7.6, 8.6, 9.6), "src_a": q(2.0, 2.5, unv=U), "snk_a": q(2.0, 2.5, unv=U),
     "tpd": q(None, 120e-9, 150e-9, note="turn-on 120 ns, turn-off 94 ns typ"), "t_rise": q(None, 25e-9, 35e-9), "t_fall": q(None, 17e-9, 25e-9),
     "deadtime": q(typ=0, note="no built-in dead time: HIN and LIN pass straight through"), "delay_match": q(mx=10e-9),
     "vb_max": q(mx=500), "iq": q(None, 125e-6, 230e-6, unv=U), "tj_max": q(mx=150), "pin_count": q(typ=14)},
    datasheet=ds("https://www.infineon.com/dgdl/ir2110.pdf")))

made.append(part("ucc27211", "driver.gate",
    {"mpn": "UCC27211", "manufacturer": "Texas Instruments", "family": "UCC2721x", "variant": "half_bridge",
     "description": "120 V boot, 4 A / 4 A half-bridge driver with 18 ns delay"},
    {"name": "SOIC-8", "mounting": "smd", "pins": pins((1, "VDD", "vdd"), (2, "HB", "vb"), (3, "HO", "ho"), (4, "HS", "hs"),
                                                       (5, "HI", "hin"), (6, "LI", "lin"), (7, "VSS", "gnd"), (8, "LO", "lo"))},
    {"vdd": q(8, None, 17), "vdd_uvlo": q(typ=7.1, unv=U), "src_a": q(typ=3.7), "snk_a": q(typ=4.5), "tpd": q(None, 18e-9, 30e-9),
     "t_rise": q(typ=7.8e-9, unv=U), "t_fall": q(typ=6e-9, unv=U), "deadtime": q(typ=0), "delay_match": q(typ=2e-9, mx=7e-9),
     "vb_max": q(mx=120), "iq": q(typ=80e-6, unv=U), "tj_max": q(mx=150), "pin_count": q(typ=8)},
    datasheet=ds("https://www.ti.com/lit/ds/symlink/ucc27211.pdf")))

made.append(part("stm32g431-ctrl", "digital.mcu",
    {"mpn": "STM32G431KB", "manufacturer": "STMicroelectronics", "family": "STM32G4",
     "description": "Cortex-M4 MCU with 12-bit 4 Msps ADC and 184 ps high-resolution timer, as a ctrl block"},
    {"name": "LQFP-32", "mounting": "smd", "pins": pins((1, "PA0 (ADC1_IN1)", "ain"), (2, "PA8 (TIM1_CH1)", "out"), (3, "VSS", "gnd"))},
    {"vdd": q(1.71, 3.3, 3.6), "adc_bits": q(typ=12), "adc_rate": q(mx=4e6, note="ADC max; the ctrl block step rate is your control-loop rate"),
     "vref": q(typ=3.3), "adc_channels": q(typ=16, unv=U), "adc_inl": q(typ=1.5, unv=U), "io_drive": q(mx=0.02), "io_rout": q(typ=40, unv=U),
     "pwm_bits": q(typ=16), "pwm_fmax": q(mx=170e6), "t_rise": q(typ=5e-9, unv=U), "tj_max": q(mx=130, unv=U), "pin_count": q(typ=32)},
    datasheet=ds("https://www.st.com/resource/en/datasheet/stm32g431kb.pdf"),
    notes="Only three of the 32 pins are mapped (one ADC input, one PWM output, ground) for the ctrl block."))

# ------------------------------------------------------------------ fuses and a resettable fuse (P4, 0.7.0)
# Time-current points: the average curves of the Littelfuse 0217 / 0218 1 A fuses read off the datasheet graph (digitised,
# so unverified), the IEC 60127-2 opening-time windows the Bel and Schurter datasheets quote (checked by
# crates/bs-cli/tests/fuse_parts_datasheet.rs, which also holds the windows), and the Bourns MF-R050 typical time-to-trip
# graph. The model must reach every point within the tolerance stated in that test.
made.append(part("littelfuse-0217001", "protection.fuse",
    {"mpn": "0217001.MXP", "manufacturer": "Littelfuse", "variant": "fast", "family": "0217",
     "description": "5x20 mm fast-acting cartridge fuse, 1 A, 250 V (IEC 60127-2 sheet 2)"},
    {"name": "5x20 mm cartridge", "mounting": "tht", "pins": pins((1, "A", "a"), (2, "B", "b"))},
    {"i_rated": q(typ=1.0), "v_rated": q(mx=250), "i2t": q(typ=1.045, note="nominal melting I2t"), "pin_count": q(typ=2)},
    curves={"tcc": {"x": "i", "x_unit": "A", "y_unit": "s",
                    "points": [[2.12, 0.454], [2.34, 0.301], [2.7, 0.2], [3.09, 0.133], [3.64, 0.088], [5.36, 0.0387], [9.68, 0.0113]],
                    "unverified": True}},
    datasheet=ds("https://www.littelfuse.com/products/fuses/cartridge-fuses/5x20mm-fuses/217.aspx"),
    notes="Average time-current curve of the 1 A fuse, read off the graph. Fast-acting: 150 % holds for an hour, 275 % opens in 50 ms to 2 s."))

made.append(part("littelfuse-0218001", "protection.fuse",
    {"mpn": "0218001.HXP", "manufacturer": "Littelfuse", "variant": "slow", "family": "0218",
     "description": "5x20 mm time-lag cartridge fuse, 1 A, 250 V (IEC 60127-2 sheet 3)"},
    {"name": "5x20 mm cartridge", "mounting": "tht", "pins": pins((1, "A", "a"), (2, "B", "b"))},
    {"i_rated": q(typ=1.0), "v_rated": q(mx=250), "i2t": q(typ=6.73, note="nominal melting I2t"), "pin_count": q(typ=2)},
    curves={"tcc": {"x": "i", "x_unit": "A", "y_unit": "s",
                    "points": [[2.1, 124.0], [2.28, 11.0], [2.57, 2.0], [3.17, 0.97]],
                    "unverified": True}},
    datasheet=ds("https://www.littelfuse.com/products/fuses/cartridge-fuses/5x20mm-fuses/218.aspx"),
    notes="Average time-current curve of the 1 A time-lag fuse, read off the graph."))

made.append(part("bel-5hf-1-r", "protection.fuse",
    {"mpn": "5HF-1-R", "manufacturer": "Bel Fuse", "variant": "fast", "family": "5HF",
     "description": "5x20 mm quick-acting cartridge fuse, 1 A, 250 V (IEC 60127-2 sheet 2)"},
    {"name": "5x20 mm cartridge", "mounting": "tht", "pins": pins((1, "A", "a"), (2, "B", "b"))},
    {"i_rated": q(typ=1.0), "v_rated": q(mx=250), "i_break": q(mx=1500, unv=True), "pin_count": q(typ=2)},
    datasheet=ds("https://www.mouser.com/datasheet/2/643/ds_cp_5hf_5hfp_series-1313158.pdf"),
    notes="The IEC 60127-2 sheet 2 opening-time windows (150 % holds 1 h, 210 % within 30 min, 275 % 50 ms - 2 s, 400 % 10 - 300 ms, 1000 % within 20 ms); the Bel average-curve graph itself was not digitised."))

made.append(part("schurter-sa-5x20-ff-2a", "protection.fuse",
    {"mpn": "SA 5x20 FF 2 A", "manufacturer": "Schurter", "variant": "veryfast", "family": "SA",
     "description": "5x20 mm super-quick-acting (FF) cartridge fuse, 2 A"},
    {"name": "5x20 mm cartridge", "mounting": "tht", "pins": pins((1, "A", "a"), (2, "B", "b"))},
    {"i_rated": q(typ=2.0), "pin_count": q(typ=2)},
    datasheet=ds("https://www.schurter.com/en/datasheet/SA_5x20"),
    notes="The super-quick-acting opening-time windows (1.2 In holds 1 h, 2 In 10 ms - 2 s, 2.75 In 4 - 50 ms, 4 In 2 - 15 ms, 10 In within 2 ms). The ordering code is the family name, not a full orderable number (unverified)."))

made.append(part("bourns-mf-r050", "protection.pptc",
    {"mpn": "MF-R050", "manufacturer": "Bourns", "description": "Resettable PPTC fuse, 0.5 A hold, 1.0 A trip, 60 V, radial"},
    {"name": "Radial leaded", "mounting": "tht", "pins": pins((1, "A", "a"), (2, "B", "b"))},
    {"ihold": q(typ=0.5, cond={"ta": 23}), "itrip": q(typ=1.0, cond={"ta": 23}), "r_min": q(typ=0.41), "r1max": q(mx=1.17, note="1 h after trip"),
     "t_trip": q(typ=2.15, note="typical curve; the table's maximum is 4.0 s"), "i_ttrip": q(typ=2.5), "vmax": q(mx=60), "pin_count": q(typ=2)},
    curves={"ttt": {"x": "i", "x_unit": "A", "y_unit": "s", "points": [[1.93, 4.39], [3.61, 0.778], [6.75, 0.142]],
                    "conditions": {"ta": 23}, "unverified": True}},
    live={"p": {"rmax": 0.77, "pd": 0.75}},
    datasheet=ds("https://www.bourns.com/docs/product-datasheets/mf-r.pdf"),
    notes="Rmax 0.77 ohm (initial) and the 0.75 W tripped dissipation are the datasheet's, entered as model parameters."))

# ------------------------------------------------------------------ boards and I2S audio modules
# Pin-level models: the supply pins draw `idd`, the I/O pins have their electrical levels. I2S data is not simulated, so
# the microphone sends nothing and the amplifier drives nothing.


def sym(sid, title, body, title_at, *spec):
    """A module symbol: spec = (pad number, name, side, x, y, role)."""
    return {"id": sid, "name": title, "body": body, "title": title, "titleAt": title_at, "pinNumbers": "hidden",
            "pins": [{"name": name, "number": num, "at": [x, y], "side": side, "role": role} for num, name, side, x, y, role in spec]}


MODULES = {"author": "EvenBetterSPICE contributors (from the makers' documents)", "created": "2026-12-06T21:00:00Z"}

# pad numbers: header U2 of the Seeed schematic (14 edge pads, 9 half holes), plus the two battery pads on the back
XIAO_L = [("1", "D0"), ("2", "D1"), ("3", "D2"), ("4", "D3"), ("5", "D4"), ("6", "D5"), ("7", "D6"),
          ("15", "D11"), ("16", "D12"), ("17", "D13"), ("18", "D14"), ("19", "D15")]
XIAO_R = [("14", "5V"), ("13", "GND"), ("12", "3V3"), ("11", "D10"), ("10", "D9"), ("9", "D8"), ("8", "D7"),
          ("21", "D19"), ("22", "D18"), ("23", "D17")]
XIAO_B = [("20", "D16"), ("BAT-", "BAT−"), ("BAT+", "BAT+")]
XIAO_FN = {"5V": "nc", "BAT−": "gnd", "BAT+": "vbat"}
XIAO_ROLE = {"5V": "power_out", "GND": "power_in", "3V3": "power_out", "BAT−": "power_in", "BAT+": "power_in"}
made.append(part("xiao-esp32s3-plus", "generic.device",
    {"mpn": "XIAO ESP32-S3 Plus", "manufacturer": "Seeed Studio", "family": "XIAO", "variant": "generic",
     "description": "ESP32-S3 board, Wi-Fi and BLE, 20 I/O pads, LiPo charger, USB-C",
     "tags": ["esp32", "esp32-s3", "xiao", "microcontroller", "board", "wifi", "ble"]},
    {"name": "XIAO 21 x 17.8 mm", "mounting": "module",
     "pins": pins(*[(n, name, XIAO_FN.get(name, name.lower())) for n, name in XIAO_L + XIAO_R + XIAO_B])},
    {},
    live={"device": "mcu", "variant": "generic",
          "p": {"title": "XIAO S3 Plus", "idd": 0.035, "vdd": 3.3,
                "pinout": " ".join(["3V3:r", "GND:r", "VBAT:b"] + [f"{n}:l" for _, n in XIAO_L]
                                   + [f"{n}:r" for _, n in XIAO_R if n[0] == "D"] + ["D16:b"])}},
    datasheet=ds("https://files.seeedstudio.com/wiki/SeeedStudio-XIAO-ESP32S3/res/XIAO_ESP32S3_Plus_V1.1_SCH_260115.pdf", "V1.1"),
    notes="GPIO of each pad: D0 to D5 = 1 to 6, D6 = 43, D7 = 44, D8 = 7, D9 = 8, D10 = 9, D11 to D15 = 38 to 42, D16 = 10 (ADC_BAT), "
          "D17 = 13, D18 = 12, D19 = 11. The board has no battery divider on D16: add one. The on-board 3.3 V converter (SGM6029, 600 mA) and "
          "the charger are not in the model: the 3V3 pin is a load, so feed it from a reg block (buck, 3.3 V, 0.6 A) between BAT+ and 3V3. "
          "The 5V pad is drawn but not connected in the model. idd 35 mA is the maker's running figure at 3.8 V on the battery pads, "
          "used here on the 3V3 pin (an estimate). With Wi-Fi active the maker gives 81 mA.",
    symbol=sym("xiao-esp32s3-plus", "XIAO ESP32-S3 Plus", [-6, -13, 6, 13], [0, -12.2],
               *[(n, name, "l", -8, -11 + 2 * k, XIAO_ROLE.get(name, "bidir")) for k, (n, name) in enumerate(XIAO_L)],
               *[(n, name, "r", 8, -11 + 2 * k, XIAO_ROLE.get(name, "bidir")) for k, (n, name) in enumerate(XIAO_R)],
               *[(n, name, "b", -3 + 3 * k, 15, XIAO_ROLE.get(name, "bidir")) for k, (n, name) in enumerate(XIAO_B)]),
    **MODULES))

made.append(part("inmp441-module", "generic.device",
    {"mpn": "INMP441", "manufacturer": "TDK InvenSense", "variant": "generic",
     "description": "I2S MEMS microphone, 24 bit, on a 6-pin breakout module", "tags": ["i2s", "microphone", "mems", "module"]},
    {"name": "6-pin breakout", "mounting": "module",
     "pins": pins(("VDD", "VDD", "vdd"), ("GND", "GND", "gnd"), ("SCK", "SCK", "sck"), ("WS", "WS", "ws"), ("SD", "SD", "sd"), ("L/R", "L/R", "l/r"))},
    {},
    live={"device": "chip", "variant": "generic", "p": {"title": "INMP441", "idd": 0.0022, "pinout": "VDD:b GND:b SCK:l WS:l SD:r L/R:b"}},
    datasheet=ds("https://invensense.tdk.com/digital/inmp441", "DS-INMP441-00 Rev 1.1"),
    notes="Supply 1.62 V to 3.63 V. idd 2.2 mA typical (2.5 mA maximum) at 3.3 V in normal mode, Table 1. SCK is the bit clock, SD the data output. "
          "L/R low sends the left channel, high the right one. The datasheet asks for 100 kOhm from SD to ground (Table 6). "
          "Pads are named by their label because the header order differs between module makers. I2S data is not simulated.",
    symbol=sym("inmp441-module", "INMP441", [-4, -4, 4, 4], [0, -3],
               ("WS", "WS", "l", -6, -2, "in"), ("SCK", "SCK", "l", -6, 0, "in"), ("SD", "SD", "r", 6, 0, "tristate"),
               ("VDD", "VDD", "b", -2, 6, "power_in"), ("GND", "GND", "b", 0, 6, "power_in"), ("L/R", "L/R", "b", 2, 6, "in")),
    **MODULES))

made.append(part("max98357a-module", "generic.device",
    {"mpn": "MAX98357A", "manufacturer": "Analog Devices", "variant": "generic",
     "description": "I2S mono class D amplifier, 3 W, on a breakout module", "tags": ["i2s", "amplifier", "class d", "audio", "module"]},
    {"name": "7-pin breakout with speaker terminal", "mounting": "module",
     "pins": pins(("VIN", "VIN", "vin"), ("GND", "GND", "gnd"), ("SD", "SD", "sd"), ("DIN", "DIN", "din"), ("LRC", "LRC", "lrc"),
                  ("BCLK", "BCLK", "bclk"), ("GAIN", "GAIN", "gain"), ("OUT+", "+", "out+"), ("OUT-", "−", "out-"))},
    {},
    live={"device": "chip", "variant": "generic",
          "p": {"title": "MAX98357A", "idd": 0.0024, "pinout": "VIN:l GND:l SD:l DIN:l LRC:l BCLK:l GAIN:l OUT+:r OUT-:r"}},
    datasheet=ds("https://www.analog.com/media/en/technical-documentation/data-sheets/max98357a-max98357b.pdf", "19-6779 Rev 13"),
    notes="Supply 2.5 V to 5.5 V. idd 2.4 mA typical at 3.7 V, quiescent (0.6 uA in shutdown, which the model does not switch to). "
          "SD below 0.16 V shuts the chip down, 0.16 V to 0.77 V plays the average of both channels, 0.77 V to 1.4 V the right one, above 1.4 V the left one. "
          "GAIN: open 9 dB, to GND 12 dB, to VIN 6 dB, 100 kOhm to GND 15 dB, 100 kOhm to VIN 3 dB. "
          "The pull resistors on SD (100 kOhm down in the chip, 1 MOhm up on the Adafruit board) and the output stage are not in the model: nothing drives the speaker.",
    symbol=sym("max98357a-module", "MAX98357A", [-4, -8, 4, 8], [0, -7.2],
               *[(n, n, "l", -6, -6 + 2 * k, role) for k, (n, role) in enumerate(
                   [("VIN", "power_in"), ("GND", "power_in"), ("SD", "in"), ("DIN", "in"), ("LRC", "in"), ("BCLK", "in"), ("GAIN", "in")])],
               ("OUT+", "+", "r", 6, -2, "out"), ("OUT-", "−", "r", 6, 2, "out")),
    **MODULES))

# the 14-pin header in the order of the maker's pin table
TFT = [("VCC", "power_in"), ("GND", "power_in"), ("CS", "in"), ("RESET", "in"), ("DC", "in"), ("SDI", "in"), ("SCK", "in"), ("LED", "in"), ("SDO", "tristate"),
       ("T_CLK", "in"), ("T_CS", "in"), ("T_DIN", "in"), ("T_DO", "tristate"), ("T_IRQ", "out")]
made.append(part("msp2807-module", "generic.device",
    {"mpn": "MSP2807", "manufacturer": "LCDWIKI", "variant": "generic",
     "description": "2.8 inch TFT touch screen, 240 x 320, SPI, ILI9341 and XPT2046, on a 14-pin module",
     "tags": ["tft", "lcd", "display", "touch", "spi", "ili9341", "xpt2046", "module"]},
    {"name": "14-pin module", "mounting": "module", "pins": pins(*[(str(k + 1), n, n.lower()) for k, (n, _) in enumerate(TFT)])},
    {},
    live={"device": "chip", "variant": "generic", "p": {"title": "ILI9341 touch", "idd": 0.094, "pinout": " ".join(f"{n}:l" for n, _ in TFT)}},
    datasheet=ds("http://www.lcdwiki.com/2.8inch_SPI_Module_ILI9341_SKU:MSP2807", "MSP2807"),
    notes="Supply 3.3 V to 5 V, logic 3.3 V. idd 94 mA is the maker's 0.31 W at 3.3 V with the backlight on (an estimate). The model draws it from VCC all the time, "
          "also with LED low. LED high lights the backlight. DC low is a command, high is data. T_IRQ is low while the screen is touched. "
          "The picture and the touch work while firmware runs (Firmware tab). Without it the pins only have their electrical levels.",
    symbol=sym("msp2807-module", "2.8\" TFT touch", [-10, -15, 12, 15], [3, -14],
               *[(str(k + 1), n, "l", -12, -13 + 2 * k, role) for k, (n, role) in enumerate(TFT)]),
    **MODULES))

print(f"{len(made)} parts:", ", ".join(made))
