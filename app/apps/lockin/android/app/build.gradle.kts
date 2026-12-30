import com.android.build.api.artifact.SingleArtifact
import java.util.Properties
import java.util.zip.ZipFile
import groovy.json.JsonSlurper
import org.gradle.api.DefaultTask
import org.gradle.api.GradleException
import org.gradle.api.file.RegularFileProperty
import org.gradle.api.tasks.InputFile
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.api.Task

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

android {
    namespace = "chrisalexanderpop.lockin.app"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        // Prod replaces this. The harness flavor keeps the id its device-owner
        // scripts already pass to dpm.
        applicationId = "dev.lockin.v2"
        minSdk = 34
        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }
        targetSdk = flutter.targetSdkVersion
        versionCode = flutter.versionCode
        versionName = flutter.versionName
        // just app build DEBUG=1 (or --debug) exports LOCKIN_SCREEN_DEBUG=1.
        manifestPlaceholders["lockinScreenDebug"] =
            if (System.getenv("LOCKIN_SCREEN_DEBUG") == "1") "true" else "false"
        manifestPlaceholders["lockinReleasePubkey"] = run {
            val pubFile = file("${rootDir}/../../../../catalog/release-pubkey.txt")
            if (pubFile.isFile) {
                pubFile.readLines()
                    .map { it.trim() }
                    .filter { it.isNotEmpty() && !it.startsWith("#") }
                    .joinToString("")
            } else {
                ""
            }
        }
    }

    signingConfigs {
        create("release") {
            val keyPropsFile = rootProject.file("key.properties")
            val keyProps = Properties()
            if (keyPropsFile.exists() && keyPropsFile.isFile) {
                keyPropsFile.inputStream().use { stream ->
                    keyProps.load(stream)
                }
            }

            // Also load from repository root .env if present
            val envProps = Properties()
            val envFile = run {
                val explicit = System.getenv("LOCKIN_ENV_FILE")
                if (!explicit.isNullOrBlank()) {
                    val f = file(explicit)
                    if (f.exists() && f.isFile) return@run f
                }
                var curr: File? = rootProject.projectDir
                while (curr != null) {
                    val candidate = File(curr, ".env")
                    if (candidate.exists() && candidate.isFile) return@run candidate
                    curr = curr.parentFile
                }
                null
            }
            if (envFile != null) {
                envFile.forEachLine { line ->
                    val trimmed = line.trim()
                    if (trimmed.isNotEmpty() && !trimmed.startsWith("#") && trimmed.contains("=")) {
                        val eq = trimmed.indexOf('=')
                        val k = trimmed.substring(0, eq).trim()
                        var v = trimmed.substring(eq + 1).trim()
                        if ((v.startsWith("\"") && v.endsWith("\"")) || (v.startsWith("'") && v.endsWith("'"))) {
                            v = v.substring(1, v.length - 1)
                        }
                        envProps.setProperty(k, v)
                    }
                }
            }

            val keystorePath = keyProps.getProperty("storeFile")
                ?: keyProps.getProperty("keystorePath")
                ?: keyProps.getProperty("LOCKIN_KEYSTORE_PATH")
                ?: envProps.getProperty("LOCKIN_KEYSTORE_PATH")
                ?: System.getenv("LOCKIN_KEYSTORE_PATH")

            val keystorePassword = keyProps.getProperty("storePassword")
                ?: keyProps.getProperty("keystorePassword")
                ?: keyProps.getProperty("LOCKIN_KEYSTORE_PASSWORD")
                ?: envProps.getProperty("LOCKIN_KEYSTORE_PASSWORD")
                ?: System.getenv("LOCKIN_KEYSTORE_PASSWORD")

            val keyAlias = keyProps.getProperty("keyAlias")
                ?: keyProps.getProperty("LOCKIN_KEY_ALIAS")
                ?: envProps.getProperty("LOCKIN_KEY_ALIAS")
                ?: System.getenv("LOCKIN_KEY_ALIAS")

            val keyPassword = keyProps.getProperty("keyPassword")
                ?: keyProps.getProperty("LOCKIN_KEY_PASSWORD")
                ?: envProps.getProperty("LOCKIN_KEY_PASSWORD")
                ?: System.getenv("LOCKIN_KEY_PASSWORD")
                ?: keystorePassword

            val hasReleaseCredentials = !keystorePath.isNullOrBlank() &&
                !keystorePassword.isNullOrBlank() &&
                !keyAlias.isNullOrBlank() &&
                !keyPassword.isNullOrBlank()

            val runningReleaseTask = gradle.startParameter.taskNames.any { raw ->
                val task = raw.substringAfterLast(':')
                (task.startsWith("assemble", ignoreCase = true) ||
                    task.startsWith("bundle", ignoreCase = true) ||
                    task.startsWith("package", ignoreCase = true) ||
                    task.startsWith("publish", ignoreCase = true) ||
                    task.startsWith("install", ignoreCase = true)) &&
                    task.contains("release", ignoreCase = true)
            }
            if (!hasReleaseCredentials && runningReleaseTask) {
                throw GradleException(
                    "Release signing credentials are required to assemble a release or bundle.",
                )
            }

            if (hasReleaseCredentials) {
                val expandedPath = if (keystorePath.startsWith("~/")) {
                    System.getProperty("user.home") + keystorePath.removePrefix("~")
                } else {
                    keystorePath
                }
                val resolvedStore = file(expandedPath)
                val targetStore = if (resolvedStore.isAbsolute) resolvedStore else rootProject.file(expandedPath)
                if (runningReleaseTask && targetStore.exists() && !targetStore.canRead()) {
                    throw GradleException(
                        "Release keystore (${targetStore.path}) is sealed by Lock-In App Overwrite Protection. " +
                            "Turn off Protect App From Overwrite in Lock-In before building a signed release.",
                    )
                }
                storeFile = targetStore
                storePassword = keystorePassword
                this.keyAlias = keyAlias
                this.keyPassword = keyPassword
            } else {
                val debugConfig = getByName("debug")
                initWith(debugConfig)
            }
        }
    }

    flavorDimensions += "track"
    productFlavors {
        create("prod") {
            dimension = "track"
            isDefault = true
            applicationId = if (project.hasProperty("dev.lockin.app")) {
                val prop = project.property("dev.lockin.app")?.toString()?.trim()
                if (prop.isNullOrEmpty() || prop.equals("true", ignoreCase = true) || prop == "1") {
                    "dev.lockin.app"
                } else {
                    prop
                }
            } else {
                System.getenv("LOCKIN_APP_ID")?.takeIf { it.isNotBlank() }
                    ?: "chrisalexanderpop.lockin.app"
            }
        }
        create("harness") {
            dimension = "track"
            // dpm set-device-owner uses
            // dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver.
            applicationId = "dev.lockin.v2"
        }
    }

    buildTypes {
        getByName("debug") {
            enableUnitTestCoverage = true
        }
        getByName("release") {
            signingConfig = signingConfigs.getByName("release")
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
    }

    // The obfs4 and snowflake programs ship as lib*.so. They have to be
    // extracted into nativeLibraryDir or Android will not exec them.
    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}

dependencies {
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    implementation("com.google.protobuf:protobuf-kotlin-lite:4.37.1")
    // The enforcer library does not always export the AAR's jni into this APK.
    implementation("com.microsoft.onnxruntime:onnxruntime-android:1.22.0")
}

// The reviewed Mozilla-signed XPI is bundled in assets. Refuse to ship an old,
// unsigned, or mismatched artifact in the APK.
val copyFirefoxXpi = tasks.register("copyFirefoxXpi") {
    group = "build"
    description = "Validate the reviewed v2 Firefox XPI in app assets"
    val xpiSourceFile = "${project.projectDir}/src/main/assets/lockin-firefox.xpi"
    val xpiSource = file(xpiSourceFile)
    val extensionPackage = file("${rootDir}/../../../../extensions/package.json")
    inputs.file(xpiSource)
    inputs.file(extensionPackage)
    doLast {
        if (!xpiSource.isFile) {
            throw GradleException("Reviewed v2 Firefox XPI is missing at $xpiSourceFile")
        }
        val manifest = ZipFile(xpiSource).use { zip ->
            val entry = zip.getEntry("manifest.json")
                ?: throw GradleException("$xpiSourceFile has no manifest.json")
            if (zip.getEntry("META-INF/mozilla.rsa") == null ||
                zip.getEntry("META-INF/mozilla.sf") == null
            ) {
                throw GradleException("$xpiSourceFile is not Mozilla-signed")
            }
            zip.getInputStream(entry).bufferedReader().use { JsonSlurper().parseText(it.readText()) as Map<*, *> }
        }
        val expectedVersion = (JsonSlurper().parse(extensionPackage) as Map<*, *>)["version"]
        val addonId = ((manifest["browser_specific_settings"] as? Map<*, *>)
            ?.get("gecko") as? Map<*, *>)?.get("id")
        val version = manifest["version"]
        if (addonId != "lockin@lockin.dev" || version != expectedVersion) {
            throw GradleException(
                "Reviewed Firefox XPI must be lockin@lockin.dev version $expectedVersion; found $addonId version $version",
            )
        }
        logger.lifecycle("Validated reviewed Mozilla-signed Firefox XPI version $version")
    }
}

// Wire into the build so assets are present for all variants.
tasks.named("preBuild").configure { dependsOn(copyFirefoxXpi) }

abstract class CheckReleaseManifestTask : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val manifest: RegularFileProperty

    @TaskAction
    fun check() {
        val file = manifest.get().asFile
        val text = file.readText()
        if (text.contains("dev.lockin.v2.harness")) {
            throw GradleException(
                "non-harness manifest $file contains a dev.lockin.v2.harness component or meta-data",
            )
        }
    }
}

val checkReleaseManifest = tasks.register("checkReleaseManifest") {
    group = "verification"
    description =
        "Fail if a non-harness merged manifest contains harness components or the harness meta-data."
}

androidComponents {
    onVariants(selector().withFlavor("track", "prod")) { variant ->
        val suffix = variant.name.replaceFirstChar { it.uppercase() }
        // AGP already registers check${Variant}Manifest.
        val taskName = "lockinRejectHarness$suffix"
        val check = tasks.register<CheckReleaseManifestTask>(taskName) {
            group = "verification"
            manifest.set(variant.artifacts.get(SingleArtifact.MERGED_MANIFEST))
        }
        // Profile and release need a separate Flutter engine download. The
        // aggregate stays on debug, which is what `flutter build apk --debug` produces.
        // assembleProdProfile and assembleProdRelease still depend on their own checks.
        if (variant.name == "prodDebug") {
            checkReleaseManifest.configure { dependsOn(check) }
        }
    }
}

// Named lazily so variant setup is not re-entered while tasks are being created.
val prodAssembles = setOf("assembleProdDebug", "assembleProdRelease", "assembleProdProfile")
tasks.configureEach {
    if (name in prodAssembles) {
        dependsOn("lockinRejectHarness${name.removePrefix("assemble")}")
    }
    if (name == "check") {
        dependsOn(checkReleaseManifest)
    }
}

afterEvaluate {
    tasks.withType<Test>().configureEach {
        if (!name.endsWith("DebugUnitTest")) return@configureEach
        val variant = name.removePrefix("test").removeSuffix("UnitTest")
        val report = "create${variant}UnitTestCoverageReport"
        if (tasks.names.contains(report)) {
            finalizedBy(report)
        }
    }
}
