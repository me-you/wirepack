// WirePack for Kotlin (Android and JVM). It uses no Android APIs, so Android apps can use it as is.
//
// Publishing to Maven Central (Central Portal), with the com.vanniktech.maven.publish plugin:
//   gradle publishToMavenCentral          uploads and validates; release it on central.sonatype.com
//   gradle publishAndReleaseToMavenCentral uploads, validates and releases
//   gradle publishToMavenLocal            installs into ~/.m2 to check the artifacts (no credentials needed)
// Credentials go in ~/.gradle/gradle.properties (never in this repository):
//   mavenCentralUsername / mavenCentralPassword  the user token from central.sonatype.com
//   signingInMemoryKey (+ signingInMemoryKeyId, signingInMemoryKeyPassword), or, without them,
//   signing.gnupg.keyName to sign with the local gpg command
import com.vanniktech.maven.publish.JavadocJar
import com.vanniktech.maven.publish.KotlinJvm
import com.vanniktech.maven.publish.SourcesJar

plugins {
    kotlin("jvm") version "2.4.20"
    `java-library`
    signing
    id("com.vanniktech.maven.publish") version "0.37.0"
}

group = "io.github.me-you"
version = "0.1.2"

repositories { mavenCentral() }

java {
    sourceCompatibility = JavaVersion.VERSION_1_8
    targetCompatibility = JavaVersion.VERSION_1_8
}

kotlin {
    compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_1_8) }
}

// The tests are interoperability tests against the Rust output; prepare the cases with tools/prepare_interop_tests.py first.
sourceSets { test { kotlin.srcDir("src/test/kotlin") } }

// Sign with the local gpg command unless an in-memory key is given (the plugin then uses that key)
val hasInMemoryKey = providers.gradleProperty("signingInMemoryKey").isPresent
val hasGpgKey = providers.gradleProperty("signing.gnupg.keyName").isPresent
if (!hasInMemoryKey && hasGpgKey) {
    signing { useGpgCmd() }
}

mavenPublishing {
    configure(KotlinJvm(javadocJar = JavadocJar.Empty(), sourcesJar = SourcesJar.Sources()))
    publishToMavenCentral()
    // Maven Central needs signatures; publishToMavenLocal also works without a key
    if (hasInMemoryKey || hasGpgKey) {
        signAllPublications()
    }

    coordinates("io.github.me-you", "wirepack", version.toString())

    pom {
        name.set("WirePack")
        description.set("WirePack: adaptive binary serialization for Web APIs (Kotlin, Android and JVM)")
        inceptionYear.set("2026")
        url.set("https://github.com/me-you/wirepack")
        licenses {
            license {
                name.set("MIT License")
                url.set("https://opensource.org/licenses/MIT")
                distribution.set("repo")
            }
            license {
                name.set("Apache License, Version 2.0")
                url.set("https://www.apache.org/licenses/LICENSE-2.0")
                distribution.set("repo")
            }
        }
        developers {
            developer {
                id.set("me-you")
                name.set("me-you")
                url.set("https://github.com/me-you")
            }
        }
        scm {
            url.set("https://github.com/me-you/wirepack")
            connection.set("scm:git:https://github.com/me-you/wirepack.git")
            developerConnection.set("scm:git:ssh://git@github.com/me-you/wirepack.git")
        }
        issueManagement {
            system.set("GitHub Issues")
            url.set("https://github.com/me-you/wirepack/issues")
        }
    }
}
