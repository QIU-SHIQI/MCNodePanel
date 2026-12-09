package com.mcserver.node.compose

import android.graphics.Bitmap
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import kotlin.math.max

/**
 * 轻量 QR Code 编码器（byte 模式，EC level M，version 1-10），无外部依赖。
 * 用于动态二维码（扫码绑定的 task_id URL 每次不同，无法用静态图片）。
 */
object QrCode {
    private val exp = IntArray(512)
    private val log = IntArray(256)
    init {
        var x = 1
        for (i in 0..254) { exp[i] = x; log[x] = i; x = x shl 1; if (x >= 0x100) x = x xor 0x11D }
        for (i in 255..511) exp[i] = exp[i - 255]
    }
    private fun gfMul(a: Int, b: Int) = if (a == 0 || b == 0) 0 else exp[log[a] + log[b]]
    private fun genPoly(degree: Int): IntArray {
        var poly = intArrayOf(1)
        for (i in 0 until degree) {
            val root = exp[i]; val next = IntArray(poly.size + 1)
            for (j in poly.indices) { next[j] = next[j] xor poly[j]; next[j + 1] = next[j + 1] xor gfMul(poly[j], root) }
            poly = next
        }
        return poly
    }
    private fun rsEncode(data: IntArray, ecCount: Int): IntArray {
        val gen = genPoly(ecCount); val result = IntArray(ecCount)
        for (byte in data) {
            val factor = byte xor result[0]
            for (i in 0 until ecCount - 1) result[i] = result[i + 1]
            result[ecCount - 1] = 0
            for (i in 0 until ecCount) result[i] = result[i] xor gfMul(gen[i + 1], factor)
        }
        return result
    }
    private data class VI(val total: Int, val ec: Int, val blocks: Int, val data: Int)
    // EC=M: (total codewords, ec per block, num blocks, data codewords)
    private val VERSIONS = listOf(
        VI(26,10,1,16), VI(44,16,1,28), VI(70,26,1,44), VI(100,18,2,64), VI(134,24,2,86),
        VI(172,16,4,108), VI(196,18,4,124), VI(242,22,4,154), VI(292,22,5,182), VI(346,26,5,216)
    )
    fun matrix(text: String): Array<BooleanArray> {
        val bytes = text.toByteArray(Charsets.UTF_8)
        var vi = -1
        for (i in VERSIONS.indices) if (bytes.size + 2 <= VERSIONS[i].data) { vi = i; break }
        if (vi < 0) throw IllegalArgumentException("内容太长")
        val info = VERSIONS[vi]
        val bits = mutableListOf<Boolean>()
        fun append(v: Int, len: Int) { for (i in len - 1 downTo 0) bits.add((v shr i) and 1 == 1) }
        append(0b0100, 4)
        append(bytes.size, if (vi < 9) 8 else 16)
        bytes.forEach { append(it.toInt() and 0xFF, 8) }
        repeat(max(0, 4 - bits.size)) { bits.add(false) }
        while (bits.size % 8 != 0) bits.add(false)
        var pad = 0xEC
        while (bits.size < info.data * 8) { append(pad, 8); pad = if (pad == 0xEC) 0x11 else 0xEC }
        val data = IntArray(info.data)
        for (i in 0 until info.data) { var v = 0; for (j in 0..7) { val idx = i*8+j; v = (v shl 1) or (if (idx < bits.size && bits[idx]) 1 else 0) }; data[i] = v }
        val blocks = info.blocks; val shortLen = info.data / blocks; val longBlocks = info.data % blocks
        val db = Array(blocks) { mutableListOf<Int>() }; var off = 0
        for (b in 0 until blocks) { val len = shortLen + if (b >= blocks - longBlocks) 1 else 0; for (i in 0 until len) db[b].add(data[off++]) }
        val eb = db.map { rsEncode(it.toIntArray(), info.ec) }
        val final = mutableListOf<Int>()
        for (i in 0 until db.maxOf { it.size }) for (b in 0 until blocks) if (i < db[b].size) final.add(db[b][i])
        for (i in 0 until info.ec) for (b in 0 until blocks) final.add(eb[b][i])
        val allBits = mutableListOf<Boolean>()
        for (byte in final) for (i in 7 downTo 0) allBits.add((byte shr i) and 1 == 1)

        val size = 17 + 4 * (vi + 1)
        val m = Array(size) { BooleanArray(size) }
        val reserved = Array(size) { BooleanArray(size) }
        fun setF(x: Int, y: Int, dark: Boolean) { if (x in 0 until size && y in 0 until size) { m[y][x] = dark; reserved[y][x] = true } }
        fun finder(cx: Int, cy: Int) { for (dy in -4..4) for (dx in -4..4) { val d = maxOf(kotlin.math.abs(dx), kotlin.math.abs(dy)); setF(cx+dx, cy+dy, d != 2 && d <= 3) } }
        finder(3,3); finder(size-4,3); finder(3,size-4)
        for (i in 8 until size-8) { setF(i,6, i%2==0); setF(6,i, i%2==0) }
        // 校准图形坐标：version 2-6 为 [6, size-7]，7-10 需按标准表补齐中间坐标
        val align = when (vi) {
            0 -> emptyList()
            1, 2, 3, 4, 5 -> listOf(6, size - 7)
            6 -> listOf(6, 22, 38)
            7 -> listOf(6, 24, 42)
            8 -> listOf(6, 26, 46)
            9 -> listOf(6, 28, 50)
            else -> listOf(6, size - 7)
        }
        for (cy in align) for (cx in align) {
            if ((cx==6&&cy==6)||(cx==6&&cy==size-7)||(cx==size-7&&cy==6)) continue
            for (dy in -2..2) for (dx in -2..2) setF(cx+dx, cy+dy, maxOf(kotlin.math.abs(dx),kotlin.math.abs(dy)) != 1)
        }
        // version >= 7 必须写入 18 位版本信息（BCH(18,6)），否则标准解码器可能拒绝识别
        if (vi >= 6) {
            val vb = versionBits(vi + 1)
            fun vbit(i: Int) = ((vb shr i) and 1) == 1
            for (i in 0 until 18) {
                setF(i % 3 + size - 11, i / 3, vbit(i))      // 右上 3x6
                setF(i / 3, i % 3 + size - 11, vbit(i))      // 左下 6x3
            }
        }
        setF(8, size-8, true)
        for (i in 0 until 9) { if (!reserved[i][8]) setF(8,i,false); if (!reserved[8][i]) setF(i,8,false) }
        for (i in 0 until 8) { setF(size-1-i,8,false); setF(8,size-1-i,false) }

        var bitIdx = 0; var upward = true; var x = size - 1
        while (x >= 1) {
            if (x == 6) x--
            val yr = if (upward) (size-1) downTo 0 else 0 until size
            for (y in yr) for (xx in listOf(x, x-1)) {
                if (reserved[y][xx]) continue
                m[y][xx] = if (bitIdx < allBits.size) allBits[bitIdx++] else false
            }
            x -= 2; upward = !upward
        }

        var bestMask = 0; var bestPenalty = Int.MAX_VALUE; var best: Array<BooleanArray>? = null
        for (mask in 0 until 8) {
            val c = m.map { it.copyOf() }.toTypedArray()
            for (y in 0 until size) for (x in 0 until size) if (!reserved[y][x] && maskBit(mask,x,y)) c[y][x] = !c[y][x]
            applyFormat(c, size, mask)
            val p = penalty(c, size)
            if (p < bestPenalty) { bestPenalty = p; bestMask = mask; best = c }
        }
        val res = best!!
        val q = 4
        val out = Array(size+q*2) { BooleanArray(size+q*2) }
        for (y in 0 until size) for (x in 0 until size) out[y+q][x+q] = res[y][x]
        return out
    }
    private fun maskBit(mask: Int, x: Int, y: Int) = when (mask) {
        0 -> (x+y)%2==0; 1 -> y%2==0; 2 -> x%3==0; 3 -> (x+y)%3==0
        4 -> (y/2+x/3)%2==0; 5 -> (x*y)%2+(x*y)%3==0
        6 -> ((x*y)%2+(x*y)%3)%2==0; 7 -> ((x+y)%2+(x*y)%3)%2==0
        else -> false
    }
    private fun bchDigit(v: Int): Int {
        var n = 0; var x = v
        while (x != 0) { n++; x = x ushr 1 }
        return n
    }
    /** BCH(18,6) 版本信息，G18 = 0x1F25。 */
    private fun versionBits(version: Int): Int {
        var d = version shl 12
        while (bchDigit(d) - bchDigit(0x1F25) >= 0) {
            d = d xor (0x1F25 shl (bchDigit(d) - bchDigit(0x1F25)))
        }
        return (version shl 12) or d
    }
    private fun applyFormat(m: Array<BooleanArray>, size: Int, mask: Int) {
        val data = mask // EC=M 的 2 位为 00
        var rem = data
        repeat(10) { rem = (rem shl 1) xor (if ((rem shr 9) and 1 == 1) 0x537 else 0) }
        val bits = ((data shl 10) or rem) xor 0x5412
        fun bit(i: Int) = (bits shr i) and 1 == 1
        // 标准 format info 位置：bit14..bit0（bit(i) 中 i 越大越靠左上）
        for (i in 0..5) m[8][i] = bit(14 - i)      // (8,0..5) = bit14..bit9
        m[8][7] = bit(8)                            // (8,7) = bit8
        m[8][8] = bit(7)                            // (8,8) = bit7
        m[7][8] = bit(6)                            // (7,8) = bit6
        for (i in 0..4) m[5 - i][8] = bit(5 - i)    // (5..1,8) = bit5..bit1
        m[0][8] = bit(0)                            // (0,8) = bit0
        // 第二份格式信息（与 python-qrcode / ZXing 一致）：
        // bit0..bit7 放右上 row 8（从最右列往左），bit8..bit14 放左下 column 8（从上往下）。
        for (i in 0..7) m[8][size - 1 - i] = bit(i)
        for (i in 8..14) m[size - 15 + i][8] = bit(i)
        m[size - 8][8] = true // 固定黑模块
    }
    private fun penalty(m: Array<BooleanArray>, size: Int): Int {
        var s = 0
        fun runs(v: Sequence<Boolean>) { var last: Boolean?=null; var run=0; v.forEach { if (it==last) run++ else { if (run>=5) s+=3+(run-5); run=1; last=it } }; if (run>=5) s+=3+(run-5) }
        for (y in 0 until size) runs(m[y].asSequence())
        for (x in 0 until size) runs((0 until size).asSequence().map { m[it][x] })
        for (y in 0 until size-1) for (x in 0 until size-1) { val c=m[y][x]; if (c==m[y][x+1]&&c==m[y+1][x]&&c==m[y+1][x+1]) s+=3 }
        val p1=listOf(true,false,true,true,true,false,true,false,false,false,false)
        val p2=listOf(false,false,false,false,true,false,true,true,true,false,true)
        for (y in 0 until size) for (x in 0 until size-10) {
            if ((0..10).all { m[y][x+it]==p1[it] }) s+=40
            if ((0..10).all { m[y][x+it]==p2[it] }) s+=40
            if ((0..10).all { m[x+it][y]==p1[it] }) s+=40
            if ((0..10).all { m[x+it][y]==p2[it] }) s+=40
        }
        return s
    }
    fun imageBitmap(text: String, px: Int = 8): ImageBitmap {
        val m = matrix(text); val n = m.size
        val bmp = Bitmap.createBitmap(n*px, n*px, Bitmap.Config.ARGB_8888)
        for (y in 0 until n) for (x in 0 until n) {
            val c = if (m[y][x]) android.graphics.Color.BLACK else android.graphics.Color.WHITE
            for (py in 0 until px) for (pxx in 0 until px) bmp.setPixel(x*px+pxx, y*px+py, c)
        }
        return bmp.asImageBitmap()
    }

    /** 1.0.9：生成 data URL，供浏览器面板直接显示动态二维码。 */
    fun dataUrl(text: String, px: Int = 7): String {
        val m = matrix(text)
        val n = m.size
        val bmp = Bitmap.createBitmap(n * px, n * px, Bitmap.Config.ARGB_8888)
        for (y in 0 until n) for (x in 0 until n) {
            val c = if (m[y][x]) android.graphics.Color.BLACK else android.graphics.Color.WHITE
            for (py in 0 until px) for (pxx in 0 until px) bmp.setPixel(x * px + pxx, y * px + py, c)
        }
        val out = java.io.ByteArrayOutputStream()
        bmp.compress(Bitmap.CompressFormat.PNG, 100, out)
        bmp.recycle()
        return "data:image/png;base64," + android.util.Base64.encodeToString(
            out.toByteArray(), android.util.Base64.NO_WRAP
        )
    }

}
