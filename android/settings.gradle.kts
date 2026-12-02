// The Android library (markdown-engine) and its demo / test app (demo).
// Build with scripts/build-android.sh (it builds the Rust core into jniLibs first).
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "markdown-engine-android"
include(":markdown-engine", ":demo")
