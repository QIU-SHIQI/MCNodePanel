plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "com.mcserver.node.compose"
    compileSdk = 35

    // 必须与已发布版本 0.9.6 使用同一签名证书（默认 debug 密钥，SHA-256 609d7d45…），
    // 否则手机上覆盖安装会报「签名冲突」。assembleDebug 产物直接可安装，无需 apksigner 重签。
    // 用 Android 默认 debug.keystore：与历史发布包一致，且换机/干净源码都能自动生成。
    val nodeKeystore = file("${System.getProperty("user.home")}/.android/debug.keystore")
    val hasNodeKeystore = nodeKeystore.exists()
    signingConfigs {
        if (hasNodeKeystore) {
            create("node") {
                storeFile = nodeKeystore
                storePassword = "android"
                keyAlias = "androiddebugkey"
                keyPassword = "android"
            }
        }
    }

    defaultConfig {
        applicationId = "com.mcserver.node.compose"
        minSdk = 26
        targetSdk = 35
        versionCode = 33
        versionName = "1.0.6"
    }

    buildTypes {
        debug {
            if (hasNodeKeystore) {
                signingConfig = signingConfigs.getByName("node")
            }
        }
        release {
            isMinifyEnabled = false
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            if (hasNodeKeystore) {
                signingConfig = signingConfigs.getByName("node")
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        compose = true
    }

    packagingOptions {
        jniLibs {
            // 节点 ELF 必须在安装后仍可执行，不能被压缩进 APK。
            useLegacyPackaging = true
        }
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.activity:activity-compose:1.9.3")

    val composeBom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.compose.foundation:foundation")

    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.8.1")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")

    debugImplementation("androidx.compose.ui:ui-tooling")
}
