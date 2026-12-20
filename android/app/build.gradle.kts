import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

// One version for both apps: the repository's VERSION file (e.g. 0.2.0).
val hbVersion = rootProject.file("../VERSION").readText().trim()
val hbVersionCode = hbVersion.split(".").map { it.toInt() }.let { (a, b, c) -> a * 10000 + b * 100 + c }

// Release signing: android/keystore.properties locally, HB_* environment variables in CI.
// Every release must use the same key, or Android refuses to install it as an update.
val signing = Properties().apply {
    val f = rootProject.file("keystore.properties")
    if (f.exists()) f.inputStream().use { load(it) }
    System.getenv("HB_KEYSTORE")?.let { setProperty("storeFile", it) }
    System.getenv("HB_KEYSTORE_PASSWORD")?.let { setProperty("storePassword", it); setProperty("keyPassword", it) }
    System.getenv("HB_KEY_ALIAS")?.let { setProperty("keyAlias", it) }
}

android {
    namespace = "app.headsetbridge"
    compileSdk { version = release(37) { minorApiLevel = 2 } }
    defaultConfig {
        applicationId = "app.headsetbridge"
        minSdk = 29
        targetSdk = 36
        versionCode = hbVersionCode
        versionName = hbVersion
    }
    signingConfigs {
        if (signing.getProperty("storeFile") != null) {
            create("release") {
                storeFile = file(signing.getProperty("storeFile"))
                storePassword = signing.getProperty("storePassword")
                keyAlias = signing.getProperty("keyAlias")
                keyPassword = signing.getProperty("keyPassword")
                // v1+v2+v3: some phone installers (e.g. HyperOS file managers) choke on v2-only APKs.
                enableV1Signing = true
                enableV2Signing = true
                enableV3Signing = true
            }
        }
    }
    buildTypes {
        release {
            signingConfigs.findByName("release")?.let { signingConfig = it }
            // R8 makes Compose several times faster; the rules keep the native bridge intact.
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    buildFeatures { compose = true; buildConfig = true }
    testOptions { unitTests.isIncludeAndroidResources = true }
}

// Rust core (.so + generated Kotlin bindings) is built by tools/build-android-core.sh.
val buildRustCore by tasks.registering(Exec::class) {
    workingDir = rootProject.projectDir.parentFile
    commandLine("./tools/build-android-core.sh")
}
tasks.named("preBuild") { dependsOn(buildRustCore) }

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.profileinstaller:profileinstaller:1.4.1")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.1")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")
    implementation("net.java.dev.jna:jna:5.19.1@aar")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.18.1")
    testImplementation("androidx.test:core:1.7.0")
}
