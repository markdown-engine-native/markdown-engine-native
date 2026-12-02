// The Android Gradle plugin from the build classpath (works offline with what is cached).
buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        classpath("com.android.tools.build:gradle:9.4.1")
    }
}
