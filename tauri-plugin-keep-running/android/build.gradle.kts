plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

android {
    // Matches `PLUGIN_IDENTIFIER` in src/lib.rs, which is how Tauri finds the class.
    namespace = "hu.dornyayse.keeprunning"
    compileSdk = 36

    defaultConfig {
        // Android 7. A foreground service is older than every Android this supports;
        // the floor is Tauri's own, not this plugin's.
        minSdk = 24

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        consumerProguardFiles("consumer-rules.pro")
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    kotlinOptions {
        jvmTarget = "1.8"
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.9.0")
    // Tauri's annotation processor reads `@TauriPlugin`/`@Command` out of the classes here,
    // and `JSObject`/`JSArray` are its own. Without this the plugin builds and is simply
    // never registered, which shows up as "plugin keep-running not found" at runtime.
    implementation(project(":tauri-android"))
}
