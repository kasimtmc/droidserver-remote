import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application")
}

// The showcase on Android: KompozActivity (the `:kompoz` module) showing the showcase's library, libshowcase.so —
// examples/showcase's own crate built as a cdylib by cargo-ndk for each ABI (`cargoNdk` below), from KompozR's
// workspace three folders up.
val kompozrWorkspace: File = rootProject.file("..").canonicalFile
val rustAbis: List<String> =
    providers.gradleProperty("kompozr.abis").get().split(',').map(String::trim).filter(String::isNotEmpty)
// The crate whose library the app is (`-Pkompozr.crate=webview`: examples/webview, the WebView's engine checked on
// Android by `cargo xtask android webview-check`), the showcase's by default; another crate's app is another app.
val rustCrate: String = providers.gradleProperty("kompozr.crate").orElse("droidserver_remote").get()
// Cargo's package of that library (its name has a hyphen where the library's has an underscore).
val rustPackage: String = providers.gradleProperty("kompozr.package").orElse("droidserver-remote").get()
// Another app packaged in this project (`cargo xtask package android --package <crate>`): its own id, name and version
// (its [package.metadata.kompoz]), else the showcase's id with the crate's name after it.
val appId: String? = providers.gradleProperty("kompozr.applicationId").orNull
val appLabel: String = providers.gradleProperty("kompozr.label").orElse("DroidServer Remote").get()
// Sürüm: `-PappVersion=1.2.3` (yayın iş akışı etiketten verir; Cargo.toml'daki sürümle aynı olmalı).
val appVersion: String = providers.gradleProperty("appVersion")
    .orElse(providers.gradleProperty("kompozr.versionName")).orElse("0.1.0").get()

// versionCode DroidServer'daki gibi: 1.2.3 → 1020399, 1.3.0-beta.1 → 1030001.
fun versionCodeOf(version: String): Int {
    val m = Regex("""^(\d+)\.(\d+)\.(\d+)(?:-[A-Za-z]*\.?(\d+)?)?$""").matchEntire(version)
        ?: error("Geçersiz sürüm: $version (beklenen 1.2.3 veya 1.3.0-beta.1)")
    val (major, minor, patch) = m.destructured.toList().take(3).map { it.toInt() }
    require(minor < 100 && patch < 100) { "Alt sürüm ve yama 100'den küçük olmalı: $version" }
    val suffix = if ('-' !in version) 99 else (m.groupValues[4].toIntOrNull() ?: 0).coerceAtMost(98)
    return ((major * 100 + minor) * 100 + patch) * 100 + suffix
}

// Yayın imzası ortam değişkenlerinden (GitHub Actions secrets). Yerelde yoksa debug anahtarıyla imzalanır
// (telefonda denemek için; yayın iş akışı anahtarsız çalışmaz).
val releaseKeystore: String? = System.getenv("ANDROID_KEYSTORE_FILE")
// Mimari başına ayrı APK (`-Pkompozr.splitAbis=true`, yayında): her biri yalnız kendi kütüphanesini taşır.
val splitAbis: Boolean = providers.gradleProperty("kompozr.splitAbis").orNull == "true"
val minSdkLevel = 29
val ndkRelease = "29.0.14206865"

android {
    namespace = "com.plyg.droidserver.remote"
    compileSdk {
        version = release(36)
    }
    ndkVersion = ndkRelease

    defaultConfig {
        applicationId = appId ?: "com.plyg.droidserver.remote"
                manifestPlaceholders["kompozrLibrary"] = rustCrate
        manifestPlaceholders["kompozrLabel"] = appLabel
        minSdk = minSdkLevel
        targetSdk = 36
        versionCode = versionCodeOf(appVersion)
        versionName = appVersion
        // (bölünmüş yayında ABI'leri splits seçer; ikisi birden olamaz)
        if (!splitAbis) {
            ndk {
                abiFilters += rustAbis
            }
        }
    }

    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.getByName(if (releaseKeystore != null) "release" else "debug")
            vcsInfo.include = false
        }
    }

    splits {
        abi {
            isEnable = splitAbis
            reset()
            include(*rustAbis.toTypedArray())
            isUniversalApk = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation(project(":kompoz"))
}

/**
 * The app's Rust library for each ABI: `cargo ndk … rustc -p showcase --lib --crate-type cdylib` (the crate is an
 * rlib for the desktop's program and tests; only here a cdylib), each `.so` put where AGP packs it. Cargo knows
 * what is up to date: it runs each build (in a second when nothing changed).
 */
abstract class CargoNdk : DefaultTask() {
    @get:Input abstract val abis: ListProperty<String>
    @get:Input abstract val crate: Property<String>
    @get:Input abstract val pkg: Property<String>
    @get:Input abstract val profile: Property<String>
    @get:Input abstract val workspace: Property<String>
    @get:Input abstract val ndkDirectory: Property<String>
    @get:Input abstract val platform: Property<Int>
    @get:OutputDirectory abstract val output: DirectoryProperty
    @get:Inject abstract val exec: ExecOperations

    @TaskAction
    fun build() {
        val out = output.get().asFile
        out.deleteRecursively()
        val cargo = mutableListOf("ndk")
        abis.get().forEach { cargo += listOf("-t", it) }
        cargo += listOf("--platform", platform.get().toString(), "rustc", "-p", pkg.get(), "--lib")
        cargo += listOf("--crate-type", "cdylib", "--profile", profile.get())
        exec.exec {
            workingDir = File(workspace.get())
            executable = "cargo"
            args(cargo)
            environment("ANDROID_NDK_HOME", ndkDirectory.get())
        }
        val target = System.getenv("CARGO_TARGET_DIR")?.let(::File) ?: File(workspace.get(), "target")
        val profileDir = if (profile.get() == "dev") "debug" else profile.get()
        val triples = mapOf(
            "arm64-v8a" to "aarch64-linux-android",
            "x86_64" to "x86_64-linux-android",
            "armeabi-v7a" to "armv7-linux-androideabi",
            "x86" to "i686-linux-android",
        )
        for (abi in abis.get()) {
            val triple = triples[abi] ?: throw GradleException("no Rust target for the ABI $abi")
            val library = "lib${crate.get()}.so"
            val built = File(target, "$triple/$profileDir/$library")
            if (!built.isFile) throw GradleException("cargo-ndk left no $built")
            built.copyTo(File(out, "$abi/$library"), overwrite = true)
        }
    }
}

val cargoNdk = tasks.register<CargoNdk>("cargoNdk") {
    abis.set(rustAbis)
    crate.set(rustCrate)
    pkg.set(rustPackage)
    profile.set(providers.gradleProperty("kompozr.cargoProfile"))
    workspace.set(kompozrWorkspace.path)
    ndkDirectory.set(androidComponents.sdkComponents.sdkDirectory.map { it.dir("ndk/$ndkRelease").asFile.path })
    platform.set(minSdkLevel)
    output.set(layout.buildDirectory.dir("rustJniLibs"))
    outputs.upToDateWhen { false }
}

androidComponents {
    onVariants { variant ->
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargoNdk, CargoNdk::output)
    }
}
