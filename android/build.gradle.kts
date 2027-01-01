buildscript {
    dependencies {
        // The Android plugin brings an older Kotlin; it must match the Compose plugin below.
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.4.21")
    }
}
plugins {
    id("com.android.application") version "9.5.3"
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21"
}

// The one place for the version; the release's tag must match it.
val version = Regex("""(?m)^version = "(.+)"""").find(file("../Cargo.toml").readText())!!.groupValues[1]

// The key of Zalo's Firebase project, which wakes the app. It stays out of the repository; without it there
// are no notifications.
val firebaseKey = System.getenv("FIREBASE_KEY").orEmpty()
    .ifEmpty { file("../signing/firebase.key").takeIf { it.exists() }?.readText().orEmpty() }.trim()

android {
    buildFeatures.buildConfig = true
    namespace = "app.zrust.unofficial"
    compileSdk = 36
    buildToolsVersion = "36.0.0"
    defaultConfig {
        applicationId = "app.zrust.unofficial"
        minSdk = 26
        targetSdk = 34
        // 0.1.0 becomes 0x01000100, the numbering of the builds before Gradle, which this one must install over.
        versionCode = version.split('.').fold(1) { code, part -> code * 256 + part.toInt() }
        versionName = version
    }
    signingConfigs.named("debug") {
        // The key that build.ps1 makes; without it, Gradle makes its own.
        val key = file("../signing/debug.keystore")
        if (key.exists()) storeFile = key
    }
    // Made-up data instead of the core: no native library, no internet permission.
    buildTypes.named("debug") {
        applicationIdSuffix = ".nativetest"
    }
    buildTypes.named("release") {
        ndk.abiFilters += "arm64-v8a"
        buildConfigField("String", "FIREBASE_KEY", "\"$firebaseKey\"")
        isMinifyEnabled = true
        isShrinkResources = true
        proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        signingConfig = signingConfigs.getByName("debug")
    }
    // build.ps1 puts the Rust core there.
    sourceSets.named("release") { jniLibs.directories += "build/rust" }
    // Compressed, which makes the download 3.5 MB smaller. The phone unpacks the library when it installs.
    packaging.jniLibs.useLegacyPackaging = true
    // Leaves out a list of the libraries that only Google can read.
    dependenciesInfo.includeInApk = false
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.06.01"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.1")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20260814") // Android has its own, but not in tests on a PC
}
