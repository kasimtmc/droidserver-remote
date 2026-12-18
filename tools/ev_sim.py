#!/usr/bin/env python3
"""Ev simülatörü: DroidServer'ın MQTT broker'ına cihaz gibi bağlanır; salon, yatak odası, mutfak ve banyoda lamba,
priz, sıcaklık, nem, duman ve kombi oynatır. Remote'un "Ev" sekmesini denemek ve göstermek için.

Öğelerin bir kısmı Home Assistant keşfiyle (homeassistant/.../config, tutulan) tanıtılır, bir kısmı yalnız konu adıyla
(ev/<oda>/<öğe>; komut ev/<oda>/<öğe>/set). Komutlara durumu geri yayınlayarak cevap verir.

    python3 tools/ev_sim.py --host 192.168.0.60 --port 1883 --user sensor --password-file parola.txt
    python3 tools/ev_sim.py ... --temizle     # keşif ve durum kayıtlarını siler, çıkar

Yalnız standart kütüphane; MQTT 3.1.1, QoS 0.
"""
import argparse, json, random, socket, struct, threading, time


def enc_len(n):
    out = b""
    while True:
        b = n % 128
        n //= 128
        out += bytes([b | (0x80 if n else 0)])
        if not n:
            return out


def s16(x):
    x = x.encode()
    return struct.pack(">H", len(x)) + x


def pkt(t, body):
    return bytes([t]) + enc_len(len(body)) + body


class Mqtt:
    def __init__(self, host, port, user, password, cid):
        self.s = socket.create_connection((host, port), timeout=10)
        body = s16("MQTT") + bytes([4, 0xC2]) + struct.pack(">H", 60) + s16(cid) + s16(user) + s16(password)
        self.s.sendall(pkt(0x10, body))
        t, b = self.read()
        if t != 0x20 or b[1] != 0:
            raise SystemExit(f"Bağlanamadı (CONNACK {b!r})")
        self.s.settimeout(None)
        self.lock = threading.Lock()

    def read(self):
        h = self.s.recv(1)
        if not h:
            raise ConnectionError("bağlantı kapandı")
        mult, n = 1, 0
        while True:
            b = self.s.recv(1)[0]
            n += (b & 127) * mult
            mult *= 128
            if not b & 128:
                break
        body = b""
        while len(body) < n:
            body += self.s.recv(n - len(body))
        return h[0], body

    def pub(self, topic, payload, retain=True):
        if not isinstance(payload, (bytes, str)):
            payload = json.dumps(payload, ensure_ascii=False)
        if isinstance(payload, str):
            payload = payload.encode()
        with self.lock:
            self.s.sendall(pkt(0x31 if retain else 0x30, s16(topic) + payload))

    def sub(self, filt):
        with self.lock:
            self.s.sendall(pkt(0x82, struct.pack(">H", 1) + s16(filt) + b"\x00"))

    def ping(self):
        with self.lock:
            self.s.sendall(b"\xc0\x00")


def dev(room, name):
    return {"name": name, "sa": room, "ids": ["evsim-" + name.lower().replace(" ", "-")], "mf": "DroidServer", "mdl": "ev_sim"}


# Keşifle tanıtılanlar (kısaltmalı anahtarlar: ESPHome/Tasmota gibi).
DISCOVERY = {
    "homeassistant/switch/evsim/salon_lamba/config": {
        "~": "evsim/salon/lamba", "name": "Tavan lambası", "uniq_id": "evsim_salon_lamba",
        "stat_t": "~/state", "cmd_t": "~/set", "dev": dev("Salon", "Salon lambası"),
    },
    "homeassistant/switch/evsim/salon_tv/config": {
        "~": "evsim/salon/tv", "name": "TV prizi", "uniq_id": "evsim_salon_tv",
        "stat_t": "~/state", "cmd_t": "~/set", "dev": dev("Salon", "Salon prizi"),
    },
    "homeassistant/sensor/evsim/salon_sicaklik/config": {
        "name": "Sıcaklık", "uniq_id": "evsim_salon_sicaklik", "stat_t": "evsim/salon/iklim",
        "val_tpl": "{{ value_json.sicaklik }}", "unit_of_meas": "°C", "dev_cla": "temperature",
        "dev": dev("Salon", "Salon sensörü"),
    },
    "homeassistant/sensor/evsim/salon_nem/config": {
        "name": "Nem", "uniq_id": "evsim_salon_nem", "stat_t": "evsim/salon/iklim",
        "val_tpl": "{{ value_json.nem }}", "unit_of_meas": "%", "dev_cla": "humidity",
        "dev": dev("Salon", "Salon sensörü"),
    },
    "homeassistant/climate/evsim/kombi/config": {
        "name": "Kombi", "uniq_id": "evsim_kombi", "modes": ["off", "heat"],
        "mode_cmd_t": "evsim/kombi/mod/set", "mode_stat_t": "evsim/kombi/mod",
        "temp_cmd_t": "evsim/kombi/hedef/set", "temp_stat_t": "evsim/kombi/hedef",
        "curr_temp_t": "evsim/kombi/oda", "act_t": "evsim/kombi/durum",
        "min_temp": 10, "max_temp": 28, "temp_step": 0.5, "dev": dev("Salon", "Kombi"),
    },
    "homeassistant/binary_sensor/evsim/mutfak_duman/config": {
        "name": "Duman dedektörü", "uniq_id": "evsim_mutfak_duman", "stat_t": "evsim/mutfak/duman",
        "pl_on": "1", "pl_off": "0", "dev_cla": "smoke", "dev": dev("Mutfak", "Duman dedektörü"),
    },
    "homeassistant/light/evsim/yatak_abajur/config": {
        "name": "Abajur", "uniq_id": "evsim_yatak_abajur", "schema": "json",
        "stat_t": "evsim/yatak/abajur", "cmd_t": "evsim/yatak/abajur/set", "brightness": True,
        "supported_color_modes": ["color_temp"], "dev": dev("Yatak odası", "Abajur"),
    },
    # Adreslenebilir LED şerit (WLED benzeri): parlaklık, renk, efekt.
    "homeassistant/light/evsim/serit/config": {
        "name": None, "uniq_id": "evsim_serit", "schema": "json", "stat_t": "evsim/salon/serit",
        "cmd_t": "evsim/salon/serit/set", "brightness": True, "supported_color_modes": ["rgb"], "effect": True,
        "effect_list": ["Solid", "Rainbow", "Breathe", "Fire"], "dev": dev("Salon", "TV arkası LED"),
    },
    "homeassistant/cover/evsim/perde/config": {
        "name": None, "uniq_id": "evsim_perde", "cmd_t": "evsim/salon/perde/set", "stat_t": "evsim/salon/perde/state",
        "pos_t": "evsim/salon/perde/position", "set_pos_t": "evsim/salon/perde/position/set",
        "dev": dev("Salon", "Perde"),
    },
    "homeassistant/fan/evsim/vantilator/config": {
        "name": None, "uniq_id": "evsim_vantilator", "cmd_t": "evsim/yatak/fan/set", "stat_t": "evsim/yatak/fan",
        "pct_cmd_t": "evsim/yatak/fan/hiz/set", "pct_stat_t": "evsim/yatak/fan/hiz", "dev": dev("Yatak odası", "Vantilatör"),
    },
    "homeassistant/lock/evsim/kapi/config": {
        "name": None, "uniq_id": "evsim_kapi", "cmd_t": "evsim/giris/kilit/set", "stat_t": "evsim/giris/kilit",
        "dev": dev("Giriş", "Kapı kilidi"),
    },
}

# Yalnız konu adıyla (keşifsiz): ev/<oda>/<öğe>, anahtarlara komut /set ile.
SWITCHES = ["ev/yatak_odasi/lamba", "ev/mutfak/lamba", "ev/mutfak/aspirator", "ev/banyo/lamba", "ev/banyo/havlupan"]
PLAIN = {
    "ev/yatak_odasi/sicaklik": 20.5,
    "ev/mutfak/sicaklik": 23.0,
    "ev/banyo/nem": 64.0,
    "ev/banyo/sicaklik": 24.5,
}
DOOR = "ev/salon/balkon_kapisi"


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--host", default="127.0.0.1")
    a.add_argument("--port", type=int, default=1883)
    a.add_argument("--user", required=True)
    a.add_argument("--password-file", required=True)
    a.add_argument("--temizle", action="store_true", help="keşif ve durum kayıtlarını sil")
    o = a.parse_args()
    pw = open(o.password_file).read().strip()
    m = Mqtt(o.host, o.port, o.user, pw, "ev-sim")

    if o.temizle:
        topics = list(DISCOVERY) + SWITCHES + list(PLAIN) + [DOOR]
        topics += ["evsim/salon/lamba/state", "evsim/salon/tv/state", "evsim/salon/iklim", "evsim/mutfak/duman",
                   "evsim/yatak/abajur", "evsim/salon/serit", "evsim/salon/perde/state", "evsim/salon/perde/position",
                   "evsim/yatak/fan", "evsim/yatak/fan/hiz", "evsim/giris/kilit", "evsim/kombi/mod", "evsim/kombi/hedef", "evsim/kombi/oda", "evsim/kombi/durum"]
        for t in topics:
            m.pub(t, b"")
        time.sleep(0.5)
        print(f"{len(topics)} kayıt silindi")
        return

    state = {
        "salon_lamba": "ON", "salon_tv": "OFF", "abajur": "OFF", "abajur_bri": 180, "abajur_ct": 370,
        "serit": {"state": "ON", "brightness": 150, "color": {"r": 255, "g": 80, "b": 0}, "effect": "Solid"},
        "perde": 100, "fan": "OFF", "fan_hiz": 40, "kilit": "LOCKED",
        "mod": "heat", "hedef": 21.5, "oda": 19.5,
        "sicaklik": 21.0, "nem": 45.0, "duman": "0",
        **{t: "off" for t in SWITCHES}, **{t: v for t, v in PLAIN.items()}, DOOR: "off",
    }
    state["ev/yatak_odasi/lamba"] = "on"

    def publish_all():
        m.pub("evsim/salon/lamba/state", state["salon_lamba"])
        m.pub("evsim/salon/tv/state", state["salon_tv"])
        m.pub("evsim/yatak/abajur", {"state": state["abajur"], "brightness": state["abajur_bri"], "color_temp": state["abajur_ct"]})
        m.pub("evsim/salon/serit", state["serit"])
        m.pub("evsim/salon/perde/position", str(state["perde"]))
        m.pub("evsim/salon/perde/state", "open" if state["perde"] > 0 else "closed")
        m.pub("evsim/yatak/fan", state["fan"])
        m.pub("evsim/yatak/fan/hiz", str(state["fan_hiz"]))
        m.pub("evsim/giris/kilit", state["kilit"])
        m.pub("evsim/salon/iklim", {"sicaklik": round(state["sicaklik"], 1), "nem": round(state["nem"])})
        m.pub("evsim/mutfak/duman", state["duman"])
        m.pub("evsim/kombi/mod", state["mod"])
        m.pub("evsim/kombi/hedef", f"{state['hedef']:g}")
        m.pub("evsim/kombi/oda", f"{state['oda']:.1f}")
        heating = state["mod"] == "heat" and state["oda"] < state["hedef"]
        m.pub("evsim/kombi/durum", "heating" if heating else ("off" if state["mod"] == "off" else "idle"))
        for t in SWITCHES + [DOOR]:
            m.pub(t, state[t])
        for t in PLAIN:
            m.pub(t, f"{state[t]:.1f}")

    for t, cfg in DISCOVERY.items():
        m.pub(t, cfg)
    publish_all()
    for f in ["evsim/+/+/set", "evsim/+/set", "evsim/+/+/+/set", "ev/+/+/set"]:
        m.sub(f)
    print("Ev simülatörü çalışıyor (Ctrl+C ile çık).", flush=True)

    def reader():
        while True:
            t, b = m.read()
            if t >> 4 != 3:
                continue
            n = struct.unpack(">H", b[:2])[0]
            topic, payload = b[2:2 + n].decode(), b[2 + n:].decode().strip()
            print("komut:", topic, payload, flush=True)
            if topic == "evsim/salon/lamba/set":
                state["salon_lamba"] = payload
            elif topic == "evsim/salon/tv/set":
                state["salon_tv"] = payload
            elif topic == "evsim/yatak/abajur/set":
                try:
                    j = json.loads(payload)
                    state["abajur"] = j.get("state", state["abajur"])
                    state["abajur_bri"] = int(j.get("brightness", state["abajur_bri"]))
                    state["abajur_ct"] = int(j.get("color_temp", state["abajur_ct"]))
                except (ValueError, TypeError):
                    pass
            elif topic == "evsim/salon/serit/set":
                try:
                    j = json.loads(payload)
                    for k in ("state", "brightness", "color", "effect"):
                        if k in j:
                            state["serit"][k] = j[k]
                except (ValueError, TypeError):
                    pass
            elif topic == "evsim/salon/perde/set":
                state["perde"] = {"OPEN": 100, "CLOSE": 0}.get(payload, state["perde"])
            elif topic == "evsim/salon/perde/position/set":
                try:
                    state["perde"] = max(0, min(100, int(float(payload))))
                except ValueError:
                    pass
            elif topic == "evsim/yatak/fan/set":
                state["fan"] = "ON" if payload.upper() == "ON" else "OFF"
            elif topic == "evsim/yatak/fan/hiz/set":
                try:
                    state["fan_hiz"] = max(0, min(100, int(float(payload))))
                except ValueError:
                    pass
            elif topic == "evsim/giris/kilit/set" and payload in ("LOCK", "UNLOCK"):
                state["kilit"] = "LOCKED" if payload == "LOCK" else "UNLOCKED"
            elif topic == "evsim/kombi/mod/set" and payload in ("off", "heat"):
                state["mod"] = payload
            elif topic == "evsim/kombi/hedef/set":
                try:
                    state["hedef"] = min(28.0, max(10.0, float(payload)))
                except ValueError:
                    pass
            elif topic.endswith("/set") and topic[:-4] in SWITCHES:
                state[topic[:-4]] = "on" if payload.lower() in ("on", "1", "true", "açık") else "off"
            publish_all()

    threading.Thread(target=reader, daemon=True).start()
    tick = 0
    while True:
        time.sleep(5)
        tick += 1
        state["sicaklik"] += random.uniform(-0.2, 0.2)
        state["nem"] = min(70, max(35, state["nem"] + random.uniform(-1, 1)))
        for t in PLAIN:
            state[t] += random.uniform(-0.2, 0.2)
        # Kombi: ısıtırken oda sıcaklığı hedefe yaklaşır, kapalıyken yavaşça düşer.
        if state["mod"] == "heat" and state["oda"] < state["hedef"]:
            state["oda"] = min(state["hedef"], state["oda"] + 0.2)
        else:
            state["oda"] = max(15.0, state["oda"] - 0.05)
        # Ara sıra mutfakta duman alarmı (yaklaşık 2 dakikada bir, 15 sn).
        state["duman"] = "1" if tick % 24 in (20, 21, 22) else "0"
        state[DOOR] = "on" if tick % 12 < 3 else "off"
        publish_all()
        m.ping()


if __name__ == "__main__":
    main()
