import java.util.Properties
import org.gradle.api.GradleException

plugins {
    id("com.android.application")
    // AGP 9 compiles Kotlin. The Compose compiler plugin stays.
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "chrisalexanderpop.lockin.wear"
    compileSdk = 36

    defaultConfig {
        applicationId = "chrisalexanderpop.lockin.wear"
        minSdk = 30
        targetSdk = 34
        versionCode = 10
        versionName = "1.3.0"
    }

    signingConfigs {
        create("release") {
            val keyPropsFile = rootProject.file("key.properties")
            val keyProps = Properties()
            if (keyPropsFile.exists() && keyPropsFile.isFile) {
                keyPropsFile.inputStream().use { keyProps.load(it) }
            }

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
                initWith(getByName("debug"))
            }
        }
    }

    buildTypes {
        getByName("release") {
            signingConfig = signingConfigs.getByName("release")
        }
    }

    buildFeatures {
        compose = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets {
        getByName("main") {
            kotlin.srcDir("../../../../packages/lockin_wear/src/main/kotlin")
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

repositories {
    google()
    mavenCentral()
}

dependencies {
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.fragment:fragment:1.8.6")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.compose.ui:ui:1.7.6")
    implementation("androidx.compose.foundation:foundation:1.7.6")
    implementation("androidx.wear.compose:compose-material:1.4.1")
    implementation("androidx.wear.compose:compose-foundation:1.4.1")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-guava:1.10.2")
    implementation("androidx.health:health-services-client:1.1.0")
}
