import java.security.MessageDigest
import java.util.Properties

plugins {
    id("com.android.application")
    id("kotlin-android")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

data class AndroidNativeTarget(val abi: String, val rustTarget: String, val clangTarget: String)

val nativePlatforms = linkedMapOf(
    "android-arm" to AndroidNativeTarget("armeabi-v7a", "armv7-linux-androideabi", "armv7a-linux-androideabi"),
    "android-arm64" to AndroidNativeTarget("arm64-v8a", "aarch64-linux-android", "aarch64-linux-android"),
    "android-x64" to AndroidNativeTarget("x86_64", "x86_64-linux-android", "x86_64-linux-android"),
)
val selectedTargets = providers.gradleProperty("target-platform")
    .orElse(nativePlatforms.keys.joinToString(",")).get().split(",").map { platform ->
        checkNotNull(nativePlatforms[platform]) { "Unsupported Android target: $platform" }
    }
val humanGmPreview = providers.gradleProperty("plynovaHumanGmPreview").orNull == "true"
val textCoachPreview = providers.gradleProperty("plynovaTextCoachPreview").orNull == "true"
check(!textCoachPreview || humanGmPreview) { "Text Coach delivery requires the separate Human GM preview." }
val gemmaSha = providers.gradleProperty("plynovaGemmaSha256").orNull.orEmpty()
val localCoach = providers.gradleProperty("plynovaLocalCoach").orNull == "true"
if (localCoach) {
    check(humanGmPreview && selectedTargets.all { it.abi == "arm64-v8a" }) {
        "Local Coach is restricted to an explicit ARM64 Human GM preview."
    }
    check(gemmaSha.matches(Regex("[0-9a-fA-F]{64}"))) {
        "Provide the official private model digest after verifying its license and source."
    }
}
val splitPerAbi = providers.gradleProperty("split-per-abi").orNull.toBoolean()
val sourceCommit = providers.gradleProperty("plynovaSourceCommit").orElse(
    providers.exec {
        workingDir(rootProject.projectDir)
        commandLine("git", "rev-parse", "HEAD")
        isIgnoreExitValue = true
    }.standardOutput.asText.map { it.trim() }
).get().takeIf { it.matches(Regex("[0-9a-f]{40}")) } ?: "unknown"
val signingFile = rootProject.file("key.properties")
val releaseKey = Properties().apply {
    if (signingFile.isFile) signingFile.inputStream().use { load(it) }
}
if (signingFile.isFile) {
    listOf("storeFile", "storePassword", "keyAlias", "keyPassword").forEach {
        check(!releaseKey.getProperty(it).isNullOrBlank()) { "Missing $it in Android key.properties" }
    }
    check(rootProject.file(releaseKey.getProperty("storeFile")).isFile) { "Release keystore does not exist" }
}

android {
    namespace = "io.github.otakuweber.chesspilot"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = JavaVersion.VERSION_17.toString()
    }

    buildFeatures { buildConfig = true }
    sourceSets.getByName("main").java.srcDir(
        if (localCoach) "src/humanGmConversation/kotlin" else "src/noHumanGmConversation/kotlin"
    )
    defaultConfig {
        buildConfigField("String", "SOURCE_COMMIT", "\"$sourceCommit\"")
        buildConfigField("boolean", "HUMAN_GM_PREVIEW", humanGmPreview.toString())
        buildConfigField("boolean", "HUMAN_GM_LOCAL_COACH", localCoach.toString())
        buildConfigField("String", "HUMAN_GM_GEMMA_SHA", "\"${if (localCoach) gemmaSha.lowercase() else ""}\"")
        applicationId = "io.github.abdullahn521.chesspilotplus" + when {
            textCoachPreview -> ".coachpreview"
            humanGmPreview -> ".humangmpreview"
            else -> ""
        }
        minSdk = flutter.minSdkVersion
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        targetSdk = flutter.targetSdkVersion
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }

    signingConfigs {
        if (signingFile.isFile) {
            create("publisher") {
                storeFile = rootProject.file(releaseKey.getProperty("storeFile"))
                storePassword = releaseKey.getProperty("storePassword")
                keyAlias = releaseKey.getProperty("keyAlias")
                keyPassword = releaseKey.getProperty("keyPassword")
            }
        }
    }
    buildTypes {
        configureEach {
            if (!splitPerAbi) {
                ndk.abiFilters.clear()
                ndk.abiFilters.addAll(selectedTargets.map { it.abi })
            }
        }
        release {
            // Keep existing test installs updateable until the publisher chooses a signing migration.
            signingConfig = signingConfigs.getByName(if (signingFile.isFile) "publisher" else "debug")
        }
    }
    packaging { jniLibs.useLegacyPackaging = true }
}

val nativeRoot = file("../../../native").canonicalFile
val engineAssets = file("${nativeRoot}/target/android-assets")
val generatedNative = layout.buildDirectory.dir("generated/nativeLibraries")
val generatedAssets = layout.buildDirectory.dir("generated/nativeAssets")
val arm64Engines = listOf("libstockfish_dotprod.so", "libstockfish_dev.so", "libstockfish_dev_dotprod.so")
val developmentNetwork = "nn-cffaa7088d7d.nnue"
val hasArm64 = selectedTargets.any { it.abi == "arm64-v8a" }
val rustBuilds = selectedTargets.map { target ->
    tasks.register<Exec>("buildRust_${target.abi.replace('-', '_')}") {
        workingDir(nativeRoot)
        val toolchain = providers.gradleProperty("rustToolchain").orNull
        commandLine(listOf("cargo") + listOfNotNull(toolchain?.let { "+$it" }) +
            listOf("build", "-p", "chesspilot-runtime", "--locked", "--target", target.rustTarget, "--release") +
            if (humanGmPreview) listOf("--features", "human-gm-preview") else emptyList())
        inputs.property("humanGmPreview", humanGmPreview)
        val windows = System.getProperty("os.name").startsWith("Windows")
        val host = if (windows) "windows-x86_64" else if (System.getProperty("os.name").startsWith("Mac")) "darwin-x86_64" else "linux-x86_64"
        val ndk = file("${android.sdkDirectory}/ndk/${android.ndkVersion}")
        val linker = "$ndk/toolchains/llvm/prebuilt/$host/bin/${target.clangTarget}24-clang${if (windows) ".cmd" else ""}"
        val prefix = "CARGO_TARGET_${target.rustTarget.uppercase().replace('-', '_')}"
        environment("${prefix}_LINKER", linker)
        environment("${prefix}_RUSTFLAGS", "-C link-arg=-Wl,-z,max-page-size=16384")
        inputs.files(fileTree(nativeRoot) { include("**/src/**/*.rs", "**/Cargo.toml", "Cargo.lock"); exclude("target/**") })
        outputs.file(file("${nativeRoot}/target/${target.rustTarget}/release/libchesspilot_runtime.so"))
    }
}
val buildRust by tasks.registering { dependsOn(rustBuilds) }
val packageNative by tasks.registering(Sync::class) {
    dependsOn(buildRust)
    selectedTargets.forEach { target ->
        from("${nativeRoot}/target/${target.rustTarget}/release/libchesspilot_runtime.so") { into(target.abi) }
        from("$engineAssets/${target.abi}") {
            include("libstockfish.so")
            if (target.abi == "arm64-v8a") include(arm64Engines)
            into(target.abi)
        }
    }
    into(generatedNative)
    doFirst {
        selectedTargets.forEach { target ->
            val names = listOf("libstockfish.so") + if (target.abi == "arm64-v8a") arm64Engines else emptyList()
            check(names.all { file("$engineAssets/${target.abi}/$it").isFile }) {
                "Prepare Android Stockfish for ${target.abi} first; see docs/BUILDING.md"
            }
        }
    }
}
val packageAssets by tasks.registering(Sync::class) {
    from("../../../assets/models/chess_detection.onnx")
    from("$engineAssets/licenses") { into("licenses") }
    from("../../../LICENSE") { into("licenses"); rename { "ChessPilot-MIT.txt" } }
    from("../../../native/runtime/third_party/chess-LICENSE.txt") { into("licenses") }
    from("../../../native/runtime/third_party/Pillow-LICENSE.txt") { into("licenses") }
    from("$engineAssets/networks/nn-1a298aa575a0.nnue") { into("networks") }
    if (hasArm64) from("$engineAssets/networks/$developmentNetwork") { into("networks") }
    into(generatedAssets)
    doFirst {
        check(file("../../../assets/models/chess_detection.onnx").isFile) { "Missing assets/models/chess_detection.onnx" }
        check(file("$engineAssets/networks/nn-1a298aa575a0.nnue").isFile) { "Prepare Android Stockfish network first" }
        check(!hasArm64 || file("$engineAssets/networks/$developmentNetwork").isFile) { "Prepare the Stockfish development network first" }
    }
    doLast {
        val model = generatedAssets.get().file("chess_detection.onnx").asFile
        val digest = MessageDigest.getInstance("SHA-256").digest(model.readBytes())
        generatedAssets.get().file("chess_detection.onnx.sha256").asFile.writeText(
            digest.joinToString("") { "%02x".format(it.toInt() and 255) } + "\n"
        )
    }
}
android.sourceSets.getByName("main").apply {
    jniLibs.srcDir(generatedNative)
    assets.srcDir(generatedAssets)
}
tasks.named("preBuild") { dependsOn(packageNative, packageAssets) }

dependencies {
    if (localCoach) implementation("com.google.ai.edge.litertlm:litertlm-android:0.16.1")
    // Android runtime exposes the C API used by the pinned ort binding; native device tests remain required.
    implementation("com.microsoft.onnxruntime:onnxruntime-android:1.23.2")
    testImplementation("junit:junit:4.13.2")
    // Flutter selects this runner on the debug runtime classpath.
    androidTestImplementation("androidx.test:runner:1.2.0")
}

flutter {
    source = "../.."
}
