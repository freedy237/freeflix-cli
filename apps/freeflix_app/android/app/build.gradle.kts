import java.io.File

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

android {
    namespace = "app.freeflix.freeflix_app"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        // TODO: Specify your own unique Application ID (https://developer.android.com/studio/build/application-id.html).
        applicationId = "app.freeflix.freeflix_app"
        // You can update the following values to match your application needs.
        // For more information, see: https://flutter.dev/to/review-gradle-config.
        minSdk = flutter.minSdkVersion
        targetSdk = flutter.targetSdkVersion
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }

    // Android refuses an update signed with another key: releases need one that
    // never changes, given by the environment.
    val keystore = System.getenv("FREEFLIX_KEYSTORE").orEmpty()
    if (keystore.isNotEmpty()) {
        signingConfigs.create("release") {
            storeFile = File(keystore)
            storePassword = System.getenv("FREEFLIX_KEYSTORE_PASSWORD")
            keyAlias = System.getenv("FREEFLIX_KEY_ALIAS")
            keyPassword = System.getenv("FREEFLIX_KEYSTORE_PASSWORD")
        }
    }

    // Libraries compressed in the APK: less than half the download, and only
    // those of the phone's processor are then unpacked.
    packaging.jniLibs.useLegacyPackaging = true

    buildTypes {
        release {
            // The debug key of this machine otherwise.
            signingConfig = signingConfigs.getByName(if (keystore.isEmpty()) "debug" else "release")
        }
    }
}

// The Rust library links against the NDK's shared C++ runtime. Flutter does
// not copy it automatically, so an APK without libc++_shared.so fails at
// startup with "flutter_rust_bridge has not been initialized". Copy the STL
// from the NDK into the generated jniLibs directory for every ABI.
val ndkCxxLibs = File(buildDir, "generated/ndkLibs")
android.sourceSets.getByName("main").jniLibs.srcDir(ndkCxxLibs)

val copyNdkCxxShared = tasks.register("copyNdkCxxShared") {
    doLast {
        val os = System.getProperty("os.name").lowercase()
        val hostTag = when {
            os.contains("mac") -> "darwin-x86_64"
            os.contains("win") -> "windows-x86_64"
            else -> "linux-x86_64"
        }
        val sdk = System.getenv("ANDROID_HOME") ?: System.getenv("ANDROID_SDK_ROOT")
            ?: (System.getProperty("user.home") + "/Android/Sdk")
        val ndk = System.getenv("ANDROID_NDK_HOME")
            ?: System.getenv("ANDROID_NDK_ROOT")
            ?: "$sdk/ndk/${android.ndkVersion ?: "28.2.13676358"}"
        val abiToTriple = mapOf(
            "arm64-v8a" to "aarch64-linux-android",
            "armeabi-v7a" to "arm-linux-androideabi",
            "x86_64" to "x86_64-linux-android",
            "x86" to "i686-linux-android",
        )
        val outRoot = ndkCxxLibs
        for ((abi, triple) in abiToTriple) {
            val source = File(ndk, "toolchains/llvm/prebuilt/$hostTag/sysroot/usr/lib/$triple/libc++_shared.so")
            if (!source.exists()) {
                throw GradleException("libc++_shared.so introuvable pour $abi: $source")
            }
            val target = File(outRoot, "$abi/libc++_shared.so")
            target.parentFile.mkdirs()
            source.copyTo(target, overwrite = true)
        }
    }
}
tasks.named("preBuild").configure { dependsOn(copyNdkCxxShared) }

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}
