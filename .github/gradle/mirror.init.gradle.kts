// Maven Central refuses the shared runners of GitHub (429) for long periods.
// Google keeps a copy of it, asked first. Only used by the workflows.
val mirror = "https://maven-central.storage-download.googleapis.com/maven2/"

beforeSettings {
    pluginManagement.repositories {
        // Everything Android comes from Google, the rest from the mirror. The
        // plugin portal sends back to Maven Central: last.
        google()
        maven(url = mirror)
        gradlePluginPortal()
    }
    @Suppress("UnstableApiUsage")
    dependencyResolutionManagement.repositories {
        maven(url = mirror)
    }
}

// Included builds may forbid repositories of their own.
if (gradle.parent == null) {
    beforeProject {
        buildscript.repositories { maven(url = mirror) }
        repositories { maven(url = mirror) }
    }
}
