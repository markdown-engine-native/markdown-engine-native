plugins {
    id("com.android.library")
}

android {
    namespace = "tech.xvanturing.markdownengine"
    compileSdk = 36
    defaultConfig {
        // Canvas.drawGlyphs (glyph ids from the engine) is Android 12+.
        minSdk = 31
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}
