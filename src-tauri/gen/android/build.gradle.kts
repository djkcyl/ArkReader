import com.android.build.api.dsl.CommonExtension
import com.android.build.api.variant.ApplicationAndroidComponentsExtension
import com.android.build.api.variant.LibraryAndroidComponentsExtension
import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.jetbrains.kotlin.gradle.tasks.KotlinCompile

buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        classpath("com.android.tools.build:gradle:9.3.1")
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.2.10")
    }
}

allprojects {
    repositories {
        google()
        mavenCentral()
    }
}

// Apply the same SDK and bytecode target to the app and generated Tauri plugins.
// finalizeDsl runs after each plugin's template has supplied its own defaults.
fun CommonExtension.applyBuildDefaults() {
    compileSdk = 37
    buildToolsVersion = "37.0.0"
    compileOptions.sourceCompatibility = JavaVersion.VERSION_17
    compileOptions.targetCompatibility = JavaVersion.VERSION_17
}
subprojects {
    plugins.withId("com.android.application") {
        extensions.configure<ApplicationAndroidComponentsExtension> {
            finalizeDsl { it.applyBuildDefaults() }
        }
    }
    plugins.withId("com.android.library") {
        extensions.configure<LibraryAndroidComponentsExtension> {
            finalizeDsl { it.applyBuildDefaults() }
        }
    }
    tasks.withType<KotlinCompile>().configureEach {
        compilerOptions.jvmTarget.set(JvmTarget.JVM_17)
    }
}

// Apply after KGP's task defaults: its relative incremental cache cannot span
// Windows drives. Gradle still caches the outputs of these Cargo plugin modules.
gradle.projectsEvaluated {
    subprojects.filter { it.projectDir.toPath().root != rootDir.toPath().root }.forEach { module ->
        module.tasks.withType<KotlinCompile>().configureEach { incremental = false }
    }
}

tasks.register("clean").configure {
    delete("build")
}

