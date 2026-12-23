// The app's rules and API client, in plain Kotlin on the JVM: no Android, so every rule is a JVM unit test.
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.kotlin.jvm)
    alias(libs.plugins.kotlin.serialization)
}

java {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
}

kotlin {
    explicitApi()
    compilerOptions { jvmTarget.set(JvmTarget.JVM_17) }
}

// The code that ships compiles against the Java 8 API: Android 8.0 (API 26, the app's minSdk) has that much, and a call
// added to Java later may be missing on the phone although every JVM test passes. Android lint does not check a module
// with no Android in it. The tests run on the JDK only and may use all of it.
tasks.compileJava {
    sourceCompatibility = "1.8"
    targetCompatibility = "1.8"
}
tasks.compileKotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_1_8)
        freeCompilerArgs.add("-Xjdk-release=1.8")
    }
}

dependencies {
    api(libs.kotlinx.serialization.json)
    api(libs.coroutines.core)
    testImplementation(kotlin("test"))
    testImplementation(libs.junit)
}
