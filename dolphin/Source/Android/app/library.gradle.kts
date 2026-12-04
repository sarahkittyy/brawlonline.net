// Brawl Online: Dolphin's Android app (this folder's sources, resources and native build) as an Android
// library, for an app that embeds Dolphin: the Brawl Online app (EmissaryRecomp's wiicompiled/android, its
// settings.gradle includes this folder as :dolphin with this build file). build.gradle.kts stays Dolphin's own app.
//
// The embedding app provides the version catalog `libs` (gradle/libs.versions.toml here) and the plugins'
// versions. Its gradle properties:
//   abis                  the ABIs to build (arm64-v8a,x86_64 by default)
//   brawlOnlineVersion    Brawl Online's release (the appVersion mm holds builds to), as for build.gradle.kts
//   dolphinVersionName    what Dolphin's about screen shows (default: git describe of this repository)
plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

@Suppress("UnstableApiUsage")
android {
    namespace = "org.dolphinemu.dolphinemu"
    compileSdk = 37
    ndkVersion = "30.0.15729638"

    buildFeatures {
        compose = true
        viewBinding = true
        buildConfig = true
        resValues = true
    }

    compileOptions {
        isCoreLibraryDesugaringEnabled = true
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    lint {
        abortOnError = false
    }

    defaultConfig {
        minSdk = 24
        // Dolphin's code reads these from its app's BuildConfig; a library's has no version or application id.
        val versionName = (project.findProperty("dolphinVersionName") as String?) ?: gitOutput("describe", "--always", "--long")
        buildConfigField("String", "VERSION_NAME", "\"$versionName\"")
        buildConfigField("String", "APPLICATION_ID", "\"net.brawlonline.emissary\"")
        buildConfigField("String", "GIT_HASH", "\"${gitOutput("rev-parse", "HEAD")}\"")
        buildConfigField("String", "BRANCH", "\"${gitOutput("rev-parse", "--abbrev-ref", "HEAD")}\"")
        // jni/CMakeLists.txt DOLPHIN_ANDROID_LIBRARY_NAME: the embedding app has a libmain.so of its own.
        buildConfigField("String", "NATIVE_LIBRARY", "\"dolphin\"")
        resValue("string", "app_name_suffixed", "Dolphin (Brawl Online)")

        externalNativeBuild {
            cmake {
                arguments(
                    "-DANDROID_STL=c++_static",
                    "-DANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES=ON",
                    "-DCMAKE_BUILD_TYPE=RelWithDebInfo",
                    "-DENABLE_TESTS=OFF",
                    "-DDOLPHIN_ANDROID_LIBRARY_NAME=dolphin",
                    "-DBRAWL_ONLINE_APP_VERSION=" + ((project.findProperty("brawlOnlineVersion") as String?) ?: "")
                )
                abiFilters(*((project.findProperty("abis") as String?) ?: "arm64-v8a,x86_64").split(",").toTypedArray())
            }
        }
    }

    buildTypes {
        debug {
            // The test harness, started by a system property (jni/MainAndroid.cpp).
            externalNativeBuild {
                cmake {
                    cFlags("-DBRAWL_ONLINE_ANDROID_HARNESS")
                    cppFlags("-DBRAWL_ONLINE_ANDROID_HARNESS")
                }
            }
        }
    }

    externalNativeBuild {
        cmake {
            path = file("../../../CMakeLists.txt")
            version = "3.25.0+"
        }
    }
}

dependencies {
    coreLibraryDesugaring(libs.desugar.jdk.libs)

    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.appcompat)
    implementation(libs.androidx.cardview)
    implementation(libs.androidx.recyclerview)
    implementation(libs.androidx.constraintlayout)
    implementation(libs.androidx.fragment.ktx)
    implementation(libs.androidx.slidingpanelayout)
    implementation(libs.material)
    implementation(libs.androidx.core.splashscreen)
    implementation(libs.androidx.preference.ktx)
    implementation(libs.androidx.profileinstaller)
    implementation(libs.androidx.lifecycle.livedata.ktx)
    implementation(libs.androidx.lifecycle.viewmodel.ktx)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.leanback)
    implementation(libs.androidx.tvprovider)
    implementation(libs.androidx.swiperefreshlayout)
    implementation(libs.coil)
    implementation(libs.coil.compose)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.filepicker)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.compose.material.icons)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.material3.adaptive)
    implementation(libs.androidx.compose.runtime.livedata)
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.tooling)
    implementation(libs.androidx.compose.ui.tooling.preview)
}

fun gitOutput(vararg args: String): String = try {
    ProcessBuilder("git", *args)
        .directory(project.projectDir)
        .redirectOutput(ProcessBuilder.Redirect.PIPE)
        .redirectError(ProcessBuilder.Redirect.PIPE)
        .start().inputStream.bufferedReader().use { it.readText() }.trim().ifEmpty { "0" }
} catch (e: Exception) {
    "0"
}
