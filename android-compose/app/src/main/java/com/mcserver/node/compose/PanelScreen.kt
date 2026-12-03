package com.mcserver.node.compose

import android.net.Uri
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView

/** 内嵌完整浏览器面板：复用节点自带的 HTML 面板，功能与电脑浏览器完全一致。 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PanelScreen(onBack: () -> Unit) {
    var webView by remember { mutableStateOf<WebView?>(null) }
    var canGoBack by remember { mutableStateOf(false) }
    var title by remember { mutableStateOf("浏览器面板") }
    var pendingFileCallback by remember { mutableStateOf<ValueCallback<Array<Uri>>?>(null) }

    val fileLauncher = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        val callback = pendingFileCallback
        pendingFileCallback = null
        callback?.onReceiveValue(if (uri == null) null else arrayOf(uri))
    }

    BackHandler {
        val view = webView
        if (view != null && view.canGoBack()) view.goBack() else onBack()
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Text(title, maxLines = 1)
                },
                navigationIcon = {
                    IconButton(onClick = {
                        val view = webView
                        if (view != null && view.canGoBack()) view.goBack() else onBack()
                    }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "返回") }
                },
                actions = {
                    IconButton(onClick = { webView?.reload() }) {
                        Icon(Icons.Filled.Refresh, contentDescription = "刷新")
                    }
                },
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = MaterialTheme.colorScheme.surface,
                    titleContentColor = MaterialTheme.colorScheme.onSurface
                )
            )
        }
    ) { padding ->
        AndroidView(
            modifier = Modifier.fillMaxSize().padding(padding),
            factory = { context ->
                WebView(context).apply {
                    settings.javaScriptEnabled = true
                    settings.domStorageEnabled = true
                    settings.allowFileAccess = true
                    settings.allowContentAccess = true
                    settings.mediaPlaybackRequiresUserGesture = false
                    webViewClient = object : WebViewClient() {
                        override fun onPageFinished(view: WebView?, url: String?) {
                            super.onPageFinished(view, url)
                            // 1.0.1：把 App 保存的密钥同步进 WebView 的 localStorage，
                            // 让内嵌面板与原生页面共用同一个 API Key。
                            if (ApiKeyStore.value.isNotBlank()) {
                                val quoted = org.json.JSONObject.quote(ApiKeyStore.value)
                                view?.evaluateJavascript(
                                    "try{localStorage.setItem('mcnode_api_key',$quoted)}catch(e){}",
                                    null
                                )
                            }
                            canGoBack = view?.canGoBack() == true
                            title = view?.title?.takeIf { it.isNotBlank() } ?: "浏览器面板"
                        }
                    }
                    webChromeClient = object : WebChromeClient() {
                        override fun onShowFileChooser(
                            view: WebView?,
                            filePathCallback: ValueCallback<Array<Uri>>?,
                            fileChooserParams: FileChooserParams?
                        ): Boolean {
                            pendingFileCallback = filePathCallback
                            return try {
                                fileLauncher.launch("*/*")
                                true
                            } catch (e: Exception) {
                                pendingFileCallback = null
                                false
                            }
                        }
                    }
                    val key = ApiKeyStore.value
                    val panelUrl = if (key.isBlank()) {
                        NodeApi.base + "/"
                    } else {
                        NodeApi.base + "/?api_key=" + java.net.URLEncoder.encode(key, "UTF-8")
                    }
                    loadUrl(panelUrl)
                }.also { webView = it }
            }
        )
    }
}
