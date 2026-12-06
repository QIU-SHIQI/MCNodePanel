package com.mcserver.node.compose

import android.util.Base64
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject
import java.security.SecureRandom
import java.util.concurrent.TimeUnit
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * QQ 机器人扫码绑定（1.0.6）。
 *
 * 与截图「连接到 QQ Bot」界面对应，走腾讯官方 q.qq.com 的扫码绑定 API：
 *   POST /lite/create_bind_task  {"key": <32字节随机 base64>} -> task_id
 *   二维码 = https://q.qq.com/qqbot/openclaw/connect.html?task_id=...&source=mcnode&_wv=2
 *   POST /lite/poll_bind_result  {"task_id":...} -> status/appid/bot_encrypt_secret/user_openid
 *   AES-256-GCM 解密：nonce(12) + ciphertext + tag(16)，密钥为 create 时的 key。
 *
 * 扫码成功后直接得到 appId + appSecret，无需手填。参考官方 SDK
 * @tencent-connect/qqbot-connector v1.2.0（qqbot-session.js）。
 */
object QqBind {
    private const val HOST = "https://q.qq.com"
    private val mediaJson = "application/json; charset=utf-8".toMediaType()
    private val client = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(15, TimeUnit.SECONDS)
        .writeTimeout(15, TimeUnit.SECONDS)
        .build()

    data class Task(val taskId: String, val bindKey: String, val qrUrl: String)
    data class Result(
        val appId: String,
        val appSecret: String,
        val userOpenid: String = ""
    )

    enum class Status { PENDING, COMPLETED, EXPIRED, ERROR }

    data class Poll(val status: Status, val result: Result? = null, val message: String = "")

    /** 生成 32 字节随机 key（base64），作为 AES-256 密钥。 */
    private fun newBindKey(): String {
        val bytes = ByteArray(32)
        SecureRandom().nextBytes(bytes)
        return Base64.encodeToString(bytes, Base64.NO_WRAP)
    }

    private suspend fun post(path: String, body: JSONObject): JSONObject = withContext(Dispatchers.IO) {
        val requestBody = body.toString().toRequestBody(mediaJson)
        val request = Request.Builder().url(HOST + path)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .post(requestBody).build()
        client.newCall(request).execute().use { response ->
            val text = response.body?.string().orEmpty()
            if (!response.isSuccessful) throw Exception("HTTP ${response.code}: ${text.take(160)}")
            val json = JSONObject(text)
            if (json.optInt("retcode", -1) != 0) {
                throw Exception(json.optString("msg", "接口返回错误"))
            }
            json
        }
    }

    /** 创建绑定任务，返回 task_id 与二维码 URL。 */
    suspend fun createTask(): Task = withContext(Dispatchers.IO) {
        val key = newBindKey()
        val data = post("/lite/create_bind_task", JSONObject().put("key", key))
        val taskId = data.optJSONObject("data")?.optString("task_id", "").orEmpty()
        if (taskId.isBlank()) throw Exception("create_bind_task 未返回 task_id")
        val qrUrl = "$HOST/qqbot/openclaw/connect.html?task_id=${encode(taskId)}&source=mcnode&_wv=2"
        Task(taskId, key, qrUrl)
    }

    /** 轮询扫码结果。status: 1=等待 2=完成 3=过期。 */
    suspend fun poll(taskId: String, bindKey: String): Poll = withContext(Dispatchers.IO) {
        try {
            val data = post("/lite/poll_bind_result", JSONObject().put("task_id", taskId))
            val obj = data.optJSONObject("data") ?: return@withContext Poll(Status.ERROR, message = "响应缺少 data")
            when (obj.optInt("status", 0)) {
                1 -> Poll(Status.PENDING)
                2 -> {
                    val appId = obj.optString("bot_appid", "")
                    val encrypted = obj.optString("bot_encrypt_secret", "")
                    if (appId.isBlank() || encrypted.isBlank()) {
                        Poll(Status.ERROR, message = "绑定成功但凭证为空")
                    } else {
                        val secret = decryptSecret(encrypted, bindKey)
                        Poll(Status.COMPLETED,
                            Result(appId, secret, obj.optString("user_openid", "")))
                    }
                }
                3 -> Poll(Status.EXPIRED)
                else -> Poll(Status.PENDING)
            }
        } catch (e: Exception) {
            Poll(Status.ERROR, message = e.message ?: "轮询失败")
        }
    }

    /** AES-256-GCM 解密：key(base64) + 密文(base64: nonce12 + ciphertext + tag16)。 */
    private fun decryptSecret(encryptedBase64: String, keyBase64: String): String {
        val key = Base64.decode(keyBase64, Base64.NO_WRAP)
        val all = Base64.decode(encryptedBase64, Base64.NO_WRAP)
        if (all.size < 28) throw Exception("加密数据长度不足")
        val nonce = all.copyOfRange(0, 12)
        // Java AES/GCM 期望密文末尾拼接 16 字节 tag（对应官方 SDK 的 setAuthTag）。
        val ciphertextWithTag = all.copyOfRange(12, all.size)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, nonce))
        return String(cipher.doFinal(ciphertextWithTag), Charsets.UTF_8)
    }

    private fun encode(value: String): String =
        java.net.URLEncoder.encode(value, "UTF-8")
}
