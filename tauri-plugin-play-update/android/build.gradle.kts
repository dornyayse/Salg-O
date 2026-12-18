plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

android {
    // Matches `PLUGIN_IDENTIFIER` in src/lib.rs, which is how Tauri finds the class.
    namespace = "hu.dornyayse.playupdate"
    compileSdk = 36

    defaultConfig {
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
    // Google Play's in-app updates: asks Play whether this user has a newer version waiting,
    // downloads it in the background and installs it — the one way a Play app may update.
    implementation("com.google.android.play:app-update:2.1.0")
    implementation(project(":tauri-android"))
}
