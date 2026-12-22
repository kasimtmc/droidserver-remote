# DroidServer Remote

[Türkçe](README.md)

A free client that connects to [DroidServer](https://plyground.org/droidserver/) from outside your home over an
**end-to-end encrypted** channel. Relays in between (Cloudflare, playit) cannot read the content. Written in Rust with [KompozR](https://github.com/kasimtmc/KompozR); the
same code on Android and Linux.

> **Status:** 0.2.0. My area needs DroidServer 1.2 or later.

## What it does

- **My area** (Alanım): the sections and devices you defined in DroidServer (lights, switches, sensors, thermostats,
  covers, locks, alarms…) appear as cards and are controlled directly. Remote assumes no names: sections, devices and
  functions are edited in DroidServer, and Remote only draws the area DroidServer publishes.
- **Connections** (Bağlantılar): the MQTT devices connected to the broker and their message counts.
- **Live** (Canlı): the latest messages on all topics as they arrive (retained ones marked).
- **Send** (Gönder): a message to any topic by hand.
- Several servers: each place's DroidServer is added as a separate server.

## How it works

1. On the phone, open DroidServer → Server → **DroidServer Remote** and tap "Create pairing code".
2. In the app, paste the pairing text into "Add server". The code works once and for 10 minutes.
3. This device's key is generated on first start and never leaves it. The phone lists paired clients; revoking one
   also closes its open connection at once.

The channel is the [Noise](https://noiseprotocol.org/) `IK` pattern (`25519`, `ChaChaPoly`, `BLAKE2s`;
[snow](https://github.com/mcginty/snow) on the client). It runs over TCP for direct access and Tailscale, and over
WebSocket (`wss://…/remote`) on Cloudflare. With "Only paired clients reach MQTT from the internet" on, MQTT's other
internet routes close.

The end of the end-to-end encryption is DroidServer: devices such as an ESP still connect to the broker on the local
network.

## Download

From the [Releases](https://github.com/kasimtmc/droidserver-remote/releases) page:

- **Android** (10 and later): `droidserver-remote-<version>-android-arm64-v8a.apk` for phones, `x86_64` for emulators.
- **Linux** (x86_64): `droidserver-remote-<version>-linux-x86_64.tar.gz`; extract it and run `droidserver-remote`.
- `SHA256SUMS` holds the files' digests.

## Layout

- [`core/`](core): the Rust core, independent of the UI: pairing text, the Noise channel (TCP, WebSocket), streams
  inside the channel, a small MQTT client. Its tests run without KompozR: `cargo test -p droidserver-remote-core`.
- [`src/`](src): the KompozR UI (Material 3): servers, pairing, devices, live messages, sending commands. Settings
  and the key live in `settings.json` (on Linux `~/.local/share/droidserver-remote`, readable only by the user).
- [`android/`](android): the Android Gradle project.

## Building

```sh
cargo run                                   # on the desktop
cargo test -p droidserver-remote-core       # the core's tests
```

Android: with [cargo-ndk](https://github.com/bbqsrc/cargo-ndk) and the Android SDK/NDK, `./gradlew assembleDebug` in
`android/` (phones only: `-Pkompozr.abis=arm64-v8a`).

A core check against a real server (pairs, reads the status, sends itself an MQTT message and receives it):

```sh
cargo run -p droidserver-remote-core --example probe -- key.json 'dsremote://pair?…' "Test"
```

## License

GPLv3, see [LICENSE](LICENSE). KompozR is Apache 2.0 licensed.
