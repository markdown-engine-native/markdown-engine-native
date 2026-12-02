plugins {
    id("com.android.application")
}

android {
    namespace = "tech.xvanturing.markdownengine.demo"
    compileSdk = 36
    defaultConfig {
        applicationId = "tech.xvanturing.markdownengine.demo"
        minSdk = 31
        targetSdk = 36
        versionCode = 1
        versionName = "0.18.0"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    // The sample documents and the editing scenarios, shared with the macOS demo.
    sourceSets.getByName("main").assets.srcDirs("../../samples", "../../tests")
}

dependencies {
    implementation(project(":markdown-engine"))
}
