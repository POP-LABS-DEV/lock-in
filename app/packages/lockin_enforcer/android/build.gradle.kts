group = "dev.lockin.enforcer"
version = "0.1.0"

buildscript {
    val kotlinVersion = "2.4.0"
    repositories {
        google()
        mavenCentral()
    }

    dependencies {
        classpath("com.android.tools.build:gradle:9.1.0")
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:$kotlinVersion")
    }
}

allprojects {
    repositories {
        google()
        mavenCentral()
    }
}

plugins {
    id("com.android.library")
}

android {
    namespace = "dev.lockin.enforcer"

    compileSdk = 36

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // src/main/gen and src/main/jniLibs come from `just core build` and `just proto build`.
    sourceSets {
        getByName("main") {
            java.srcDirs("src/main/kotlin", "src/main/gen")
            // AGP compiles .java from java.srcDirs and .kt only from the Kotlin set.
            kotlin.srcDir("src/main/gen")
            kotlin.srcDir("../../lockin_wear/src/main/kotlin")
            jniLibs.srcDirs("src/main/jniLibs")
            // catalog/browsers.json. The install gate looks apps up. Detection does not.
            assets.srcDir("../../../../catalog")
        }
    }

    defaultConfig {
        minSdk = 34
    }

    buildTypes {
        getByName("debug") {
            enableUnitTestCoverage = true
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

dependencies {
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    implementation("net.java.dev.jna:jna:5.18.1@aar")
    implementation("com.google.protobuf:protobuf-kotlin-lite:4.37.1")
    implementation("androidx.health.connect:connect-client:1.1.0")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-ktx:1.9.3")
    implementation("dev.rikka.shizuku:api:13.1.5")
    implementation("dev.rikka.shizuku:provider:13.1.5")
    // Packages libonnxruntime.so. lockin-ffi loads it with --features vision.
    // Weights stay out of the APK.
    implementation("com.microsoft.onnxruntime:onnxruntime-android:1.22.0")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
    // The Android AAR has no Linux JNA dispatcher for host native-boundary tests.
    testRuntimeOnly("net.java.dev.jna:jna:5.18.1@jar")
}

tasks.withType<Test>().configureEach {
    systemProperty("jna.library.path", rootProject.file("../../../../target/debug").absolutePath)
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
