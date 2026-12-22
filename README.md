# DroidServer Remote

[English](README.en.md)

[DroidServer](https://plyground.org/droidserver/)'a evin dışından **uçtan uca şifreli** bağlanan ücretsiz istemci.
Aradaki aktarıcılar (Cloudflare, playit) içeriği göremez. Rust ve [KompozR](https://github.com/kasimtmc/KompozR) ile
yazılır; Android ve Linux'ta aynı kod.

> **Durum:** 0.2.0. Alanım için DroidServer 1.2 ya da üstü gerekir.

## Neler yapar?

- **Alanım:** DroidServer'da tanımladığınız bölümler ve cihazlar (ışık, anahtar, sensör, termostat, perde, kilit,
  alarm…) kartlar hâlinde görünür ve doğrudan kontrol edilir. Remote hiçbir ad varsaymaz: bölümler, cihazlar ve
  işlevler DroidServer'da düzenlenir, Remote yalnız DroidServer'ın yayınladığı alanı çizer.
- **Bağlantılar:** broker'a bağlı MQTT cihazları ve mesaj sayıları.
- **Canlı:** tüm konulardaki son mesajlar, geldikçe (tutulan mesajlar işaretli).
- **Gönder:** herhangi bir konuya elle mesaj.
- Birden çok sunucu: her yerin DroidServer'ı ayrı sunucu olarak eklenir.

## Nasıl çalışır?

1. Telefonda DroidServer → Sunucu → **DroidServer Remote**'u açın ve "Eşleştirme kodu oluştur"a dokunun.
2. Uygulamada "Sunucu ekle"ye eşleştirme metnini yapıştırın. Kod tek kullanımlıktır ve 10 dakika geçerlidir.
3. Bu cihazın anahtarı ilk açılışta üretilir ve yalnız bu cihazda kalır. Telefon eşleştirilmiş istemcileri listeler;
   birini iptal ettiğinizde açık bağlantısı da hemen kapanır.

Kanal [Noise](https://noiseprotocol.org/) `IK` kalıbıdır (`25519`, `ChaChaPoly`, `BLAKE2s`; istemcide
[snow](https://github.com/mcginty/snow)). Doğrudan erişim ve Tailscale'de TCP, Cloudflare'de WebSocket (`wss://…/remote`)
üzerinden gider. Telefonda "İnternetten MQTT'ye yalnız eşleştirilmiş istemci" açıkken MQTT'nin diğer internet yolları kapanır.

Uçtan uca şifrelemenin ucu DroidServer'dır: ESP gibi cihazlar broker'a yine yerel ağdan bağlanır.

## İndirme

[Sürümler](https://github.com/kasimtmc/droidserver-remote/releases) sayfasından:

- **Android** (10 ve üstü): `droidserver-remote-<sürüm>-android-arm64-v8a.apk` telefonlar için, `x86_64`
  öykünücüler içindir.
- **Linux** (x86_64): `droidserver-remote-<sürüm>-linux-x86_64.tar.gz`; açıp `droidserver-remote`'u çalıştırın.
- `SHA256SUMS` dosyaların özetleridir.

## Yapı

- [`core/`](core): arayüzden bağımsız Rust çekirdeği: eşleştirme metni, Noise kanalı (TCP, WebSocket), kanal içi
  akışlar, küçük MQTT istemcisi. Testleri KompozR'suz çalışır: `cargo test -p droidserver-remote-core`.
- [`src/`](src): KompozR ile arayüz (Material 3): sunucular, eşleştirme, cihazlar, canlı mesajlar, komut gönderme.
  Ayarlar ve anahtar `settings.json`'dadır (Linux'ta `~/.local/share/droidserver-remote`, yalnız kullanıcıya açık).
- [`android/`](android): Android'in Gradle projesi.

## Derleme

```sh
cargo run                                   # masaüstünde
cargo test -p droidserver-remote-core       # çekirdeğin testleri
```

Android: [cargo-ndk](https://github.com/bbqsrc/cargo-ndk) ve Android SDK/NDK ile `android/` içinde
`./gradlew assembleDebug` (yalnızca telefon için `-Pkompozr.abis=arm64-v8a`).

Gerçek bir sunucuya karşı çekirdek denemesi (eşleşir, durumu okur, MQTT'de kendine mesaj gönderip alır):

```sh
cargo run -p droidserver-remote-core --example probe -- anahtar.json 'dsremote://pair?…' "Deneme"
```

## Lisans

GPLv3, bkz. [LICENSE](LICENSE). KompozR Apache 2.0 lisanslıdır.
