plugins {
    id("com.android.application") version "9.2.0"
    id("org.jetbrains.kotlin.android") version "2.3.21"
}

android {
    namespace = "dev.lockin.v2.harness"
    compileSdk = 35

    defaultConfig {
        applicationId = "dev.lockin.v2.harness"
        minSdk = 30
        targetSdk = 35
        versionCode = 1
        versionName = "1.0"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildTypes {
        debug {
            enableUnitTestCoverage = true
        }
        release {
            isMinifyEnabled = false
        }
    }

    packaging {
        resources {
            excludes += setOf(
                "META-INF/LICENSE.md",
                "META-INF/LICENSE-notice.md",
                "META-INF/AL2.0",
                "META-INF/LGPL2.1",
            )
        }
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }

    // Unit-tests the v2 Device Owner flag applier. It is not packaged in the scenarios APK.
    sourceSets.getByName("test") {
        kotlin.srcDir(
            rootProject.file("../../app/apps/lockin/android/app/src/main/kotlin/dev/lockin/v2/protections"),
        )
        kotlin.srcDir(
            rootProject.file("../../app/apps/lockin/android/app/src/test/kotlin/dev/lockin/v2/protections"),
        )
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

dependencies {
    implementation("com.microsoft.onnxruntime:onnxruntime-android:1.22.0")
    // On the app classpath so one installed APK can run
    // am instrument dev.lockin.v2.harness/androidx.test.runner.AndroidJUnitRunner.
    implementation("androidx.test:runner:1.6.1")
    implementation("androidx.test.ext:junit:1.2.1")
    // 2.3.0 (v1 catalog) has no UiDevice window list. 2.4.0-beta02 is already cached.
implementation("androidx.test.uiautomator:uiautomator:2.4.0-beta02")
    implementation("junit:junit:4.13.2")
    testImplementation("junit:junit:4.13.2")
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
