//! 0.4.1：零依赖 ZIP / DEFLATE 实现（只用 std，不用 zlib / 不用构建脚本）。
//!
//! 面板文件管理要像 MCSManager / Pterodactyl 那样在浏览器里直接压缩、解压、下载、
//! 上传压缩包，但 mc-node 是单文件 rustc 交叉编译的 ELF，既不能引第三方 crate，
//! 也不方便在 Android 上 spawn 外部 unzip 命令。所以这里手写最小可用的：
//!   * `write_zip`   —— 打包：逐条目尝试真实 DEFLATE 压缩（fixed Huffman + LZ77），
//!                      压不动就自动回退 ZIP_STORED，保证体积不会反而变大；
//!   * `read_zip`    —— 解包：支持 ZIP_STORED(0) 与 ZIP_DEFLATE(8)，即 7-Zip /
//!                      WinRAR / Windows 资源管理器 / Python zipfile 生成的常规包；
//!   * `inflate_raw` —— 完整的 raw DEFLATE 解码（stored / fixed / dynamic Huffman）；
//!   * `list_zip`    —— 只读中央目录预览条目，不解压数据。
//!
//! 本模块刻意不引用任何 `crate::` 路径，因此既能被 `mod zip;` 编译进节点，
//! 也可以单独 `rustc --test src/zip.rs` 在 PC 上跑单元测试。

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};

/* ---------------- 通用小工具 ---------------- */

fn le16(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn le32(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

fn put16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn checked<'a>(data: &'a [u8], at: usize, len: usize, what: &str) -> Result<&'a [u8], String> {
    let end = at
        .checked_add(len)
        .ok_or_else(|| format!("{what} 长度溢出"))?;
    if end > data.len() {
        return Err(format!("{what} 越界（需要 {len} 字节，实际只有 {}）", data.len().saturating_sub(at)));
    }
    Ok(&data[at..end])
}

/// CRC-32（IEEE 802.3，与 ZIP / zlib 一致）。运行时建表，避免静态表占用 .rodata。
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut value = i as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 != 0 {
                (value >> 1) ^ 0xedb8_8320
            } else {
                value >> 1
            };
            bit += 1;
        }
        table[i] = value;
        i += 1;
    }
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc = (crc >> 8) ^ table[((crc ^ byte as u32) & 0xff) as usize];
    }
    crc ^ 0xffff_ffff
}

/* ---------------- DEFLATE 位流 ---------------- */

/// DEFLATE 位流读取器：字节内按 LSB -> MSB 逐位读。
struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, bit: 0 }
    }

    /// 按 LSB-first 读 `count` 位（用于整数、extra bits、块头）。
    fn read(&mut self, count: u32) -> Result<u32, String> {
        let mut value = 0u32;
        for i in 0..count {
            let byte = *self
                .data
                .get(self.pos)
                .ok_or_else(|| "DEFLATE 数据意外结束".to_owned())?;
            let bit = ((byte >> self.bit) & 1) as u32;
            value |= bit << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(value)
    }

    /// 丢弃当前字节剩余位，对齐到下一字节边界（STORED 块要求）。
    fn align(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }
}

/// DEFLATE 位流写入器。
struct BitWriter {
    out: Vec<u8>,
    current: u32,
    bits: u32,
}

impl BitWriter {
    fn new() -> Self {
        Self { out: Vec::new(), current: 0, bits: 0 }
    }

    /// LSB-first 写入 `count` 位。
    fn put(&mut self, value: u32, count: u32) {
        for i in 0..count {
            self.current |= ((value >> i) & 1) << self.bits;
            self.bits += 1;
            if self.bits == 8 {
                self.out.push(self.current as u8);
                self.current = 0;
                self.bits = 0;
            }
        }
    }

    /// Huffman 码字按 MSB-first 传输：逐位从最高位写到最低位。
    fn put_code(&mut self, code: u32, len: u32) {
        for i in (0..len).rev() {
            self.put((code >> i) & 1, 1);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.out.push(self.current as u8);
        }
        self.out
    }
}

/* ---------------- Huffman ---------------- */

/// canonical Huffman 解码表：`table[len][code] = symbol`（MSB-first 数值索引）。
struct Huffman {
    table: Vec<Vec<i32>>,
}

impl Huffman {
    fn build(lengths: &[u8]) -> Result<Huffman, String> {
        let mut counts = [0u32; 16];
        for &len in lengths {
            if len > 15 {
                return Err("Huffman 码长超过 15".into());
            }
            if len > 0 {
                counts[len as usize] += 1;
            }
        }
        // RFC 1951 3.2.2：按码长生成 canonical 起始码（MSB-first 数值）。
        let mut next_code = [0u32; 16];
        let mut code = 0u32;
        for bits in 1..=15usize {
            code = (code + counts[bits - 1]) << 1;
            next_code[bits] = code;
        }
        let mut table: Vec<Vec<i32>> = Vec::with_capacity(16);
        table.push(Vec::new()); // len 0 占位
        for len in 1..=15usize {
            table.push(vec![-1i32; 1usize << len]);
        }
        for (symbol, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let l = len as usize;
            let c = next_code[l] as usize;
            if c >= table[l].len() {
                return Err("Huffman 码表溢出（码长分布不合法）".into());
            }
            table[l][c] = symbol as i32;
            next_code[l] += 1;
        }
        Ok(Huffman { table })
    }

    /// 逐位累积（`acc = acc<<1 | bit`），第一个到达的位即码字最高位。
    fn decode(&self, bits: &mut BitReader<'_>) -> Result<usize, String> {
        let mut acc = 0u32;
        for len in 1..=15usize {
            let bit = bits.read(1)?;
            acc = (acc << 1) | bit;
            let row = &self.table[len];
            if (acc as usize) < row.len() {
                let symbol = row[acc as usize];
                if symbol >= 0 {
                    return Ok(symbol as usize);
                }
            }
        }
        Err("非法的 Huffman 码字".into())
    }
}

fn fixed_lit() -> Huffman {
    let mut lengths = [0u8; 288];
    for symbol in 0..=143 {
        lengths[symbol] = 8;
    }
    for symbol in 144..=255 {
        lengths[symbol] = 9;
    }
    for symbol in 256..=279 {
        lengths[symbol] = 7;
    }
    for symbol in 280..=287 {
        lengths[symbol] = 8;
    }
    Huffman::build(&lengths).expect("固定字面量表恒定合法")
}

fn fixed_dist() -> Huffman {
    Huffman::build(&[5u8; 32]).expect("固定距离表恒定合法")
}

/// 固定 Huffman 的字面/长度码字（MSB-first 数值, 位数）。
fn fixed_lit_code(symbol: usize) -> (u32, u32) {
    match symbol {
        0..=143 => (0x30 + symbol as u32, 8),
        144..=255 => (0x190 + (symbol - 144) as u32, 9),
        256..=279 => ((symbol - 256) as u32, 7),
        _ => (0xc0 + (symbol - 280) as u32, 8),
    }
}

/* ---------------- 长度 / 距离码表（RFC 1951 3.2.5） ---------------- */

const LEN_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
    131, 163, 195, 227, 258,
];
const LEN_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
    13, 13,
];

const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/* ---------------- raw DEFLATE 解码 ---------------- */

fn dynamic_tables(bits: &mut BitReader<'_>) -> Result<(Huffman, Huffman), String> {
    let hlit = bits.read(5)? as usize + 257;
    let hdist = bits.read(5)? as usize + 1;
    let hclen = bits.read(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err("动态 Huffman 表头数值越界".into());
    }
    let mut cl_lengths = [0u8; 19];
    for i in 0..hclen {
        cl_lengths[CL_ORDER[i]] = bits.read(3)? as u8;
    }
    let code_length_table = Huffman::build(&cl_lengths)?;
    let total = hlit + hdist;
    let mut lengths: Vec<u8> = Vec::with_capacity(total + 18);
    while lengths.len() < total {
        let symbol = code_length_table.decode(bits)?;
        match symbol {
            0..=15 => lengths.push(symbol as u8),
            16 => {
                let previous = *lengths
                    .last()
                    .ok_or_else(|| "重复码 16 缺少前一位码长".to_owned())?;
                let repeat = bits.read(2)? as usize + 3;
                for _ in 0..repeat {
                    lengths.push(previous);
                }
            }
            17 => {
                let repeat = bits.read(3)? as usize + 3;
                for _ in 0..repeat {
                    lengths.push(0);
                }
            }
            18 => {
                let repeat = bits.read(7)? as usize + 11;
                for _ in 0..repeat {
                    lengths.push(0);
                }
            }
            _ => return Err("非法的码长符号".into()),
        }
    }
    lengths.truncate(total);
    let lit = Huffman::build(&lengths[..hlit])?;
    let dist = Huffman::build(&lengths[hlit..])?;
    Ok((lit, dist))
}

fn inflate_block(
    bits: &mut BitReader<'_>,
    lit: &Huffman,
    dist: &Huffman,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    loop {
        let symbol = lit.decode(bits)?;
        if symbol < 256 {
            out.push(symbol as u8);
        } else if symbol == 256 {
            return Ok(());
        } else if symbol <= 285 {
            let index = symbol - 257;
            let length = LEN_BASE[index] + bits.read(LEN_EXTRA[index])? as usize;
            let distance_symbol = dist.decode(bits)?;
            if distance_symbol >= 30 {
                return Err("非法的距离码".into());
            }
            let distance =
                DIST_BASE[distance_symbol] + bits.read(DIST_EXTRA[distance_symbol])? as usize;
            if distance == 0 || distance > out.len() {
                return Err(format!("DEFLATE 回退距离越界（{distance} > {}）", out.len()));
            }
            let start = out.len() - distance;
            // 逐字节重读以支持「匹配长度 > 距离」的重叠拷贝。
            for offset in 0..length {
                let byte = out[start + offset];
                out.push(byte);
            }
        } else {
            return Err("非法的长度码".into());
        }
    }
}

/// 解压一段 raw DEFLATE（zlib 的 `-MAX_WBITS` 输出，ZIP 里 method=8 用的就是它）。
pub fn inflate_raw(data: &[u8], size_hint: usize) -> Result<Vec<u8>, String> {
    let mut bits = BitReader::new(data);
    let mut out: Vec<u8> = Vec::with_capacity(size_hint.min(64 * 1024 * 1024).max(1024));
    let (fixed_lit, fixed_dist) = (fixed_lit(), fixed_dist());
    loop {
        let final_block = bits.read(1)?;
        let block_type = bits.read(2)?;
        match block_type {
            0 => {
                bits.align();
                let len = bits.read(16)? as usize;
                let nlen = bits.read(16)? as usize;
                if len ^ 0xffff != nlen {
                    return Err("STORED 块长度校验失败".into());
                }
                let start = bits.pos;
                let raw = checked(data, start, len, "STORED 块数据")?;
                out.extend_from_slice(raw);
                bits.pos = start + len;
            }
            1 => inflate_block(&mut bits, &fixed_lit, &fixed_dist, &mut out)?,
            2 => {
                let (lit, dist) = dynamic_tables(&mut bits)?;
                inflate_block(&mut bits, &lit, &dist, &mut out)?;
            }
            _ => return Err("非法的 DEFLATE 块类型 3（保留）".into()),
        }
        if final_block == 1 {
            break;
        }
    }
    Ok(out)
}

/* ---------------- raw DEFLATE 编码（简易 fixed Huffman + LZ77） ---------------- */

fn hash3(a: u8, b: u8, c: u8) -> usize {
    (((a as usize) << 10) ^ ((b as usize) << 5) ^ (c as usize)) & 0x7fff
}

fn emit_lit(writer: &mut BitWriter, symbol: usize) {
    let (code, len) = fixed_lit_code(symbol);
    writer.put_code(code, len);
}

fn emit_length(writer: &mut BitWriter, length: usize) {
    let mut index = 0usize;
    for candidate in 0..29 {
        if LEN_BASE[candidate] <= length {
            index = candidate;
        }
    }
    let extra = length - LEN_BASE[index];
    emit_lit(writer, 257 + index);
    writer.put(extra as u32, LEN_EXTRA[index]);
}

fn emit_distance(writer: &mut BitWriter, distance: usize) {
    let mut index = 0usize;
    for candidate in 0..30 {
        if DIST_BASE[candidate] <= distance {
            index = candidate;
        }
    }
    let extra = distance - DIST_BASE[index];
    writer.put_code(index as u32, 5);
    writer.put(extra as u32, DIST_EXTRA[index]);
}

/// 生成一段合法 raw DEFLATE：单个 fixed-Huffman 块，LZ77 用 32K 窗口 + 哈希链。
/// 压缩率不如 zlib 的最优策略，但零依赖、实现确定，且对所有标准解压器完全兼容。
pub fn deflate_raw(data: &[u8]) -> Vec<u8> {
    let mut writer = BitWriter::new();
    writer.put(1, 1); // BFINAL = 1
    writer.put(1, 2); // BTYPE = 01 (fixed Huffman)

    let length = data.len();
    if length == 0 {
        emit_lit(&mut writer, 256); // EOB
        return writer.finish();
    }

    let mut head = vec![usize::MAX; 1 << 15];
    let mut prev = vec![usize::MAX; length];
    let mut position = 0usize;
    while position < length {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        if position + 2 < length {
            let h = hash3(data[position], data[position + 1], data[position + 2]);
            let mut candidate = head[h];
            let mut examined = 0;
            while candidate != usize::MAX && examined < 64 {
                let distance = position - candidate;
                if distance > 32768 {
                    break;
                }
                let limit = (length - position).min(258);
                let mut matched = 0usize;
                while matched < limit && data[candidate + matched] == data[position + matched] {
                    matched += 1;
                }
                if matched > best_len {
                    best_len = matched;
                    best_dist = distance;
                    if matched >= 258 {
                        break;
                    }
                }
                candidate = prev[candidate];
                examined += 1;
            }
        }
        if best_len >= 3 {
            emit_length(&mut writer, best_len);
            emit_distance(&mut writer, best_dist);
            for offset in 0..best_len {
                let at = position + offset;
                if at + 2 < length {
                    let h = hash3(data[at], data[at + 1], data[at + 2]);
                    prev[at] = head[h];
                    head[h] = at;
                }
            }
            position += best_len;
        } else {
            emit_lit(&mut writer, data[position] as usize);
            if position + 2 < length {
                let h = hash3(data[position], data[position + 1], data[position + 2]);
                prev[position] = head[h];
                head[h] = position;
            }
            position += 1;
        }
    }
    emit_lit(&mut writer, 256); // EOB
    writer.finish()
}

/* ---------------- ZIP 结构 ---------------- */

const SIG_LOCAL: u32 = 0x0403_4b50;
const SIG_CENTRAL: u32 = 0x0201_4b50;
const SIG_EOCD: u32 = 0x0605_4b50;

// DOS 时间/日期固定为 2026-01-01 00:00:00，避免平台 API 差异。
const DOS_TIME: u16 = 0;
const DOS_DATE: u16 = (46 << 9) | (1 << 5) | 1;

/// 打包输入：相对路径（ZIP 内名称）+ 原始字节。目录请以 `/` 结尾且 data 为空。
pub struct ZipInput<'a> {
    pub name: String,
    pub data: &'a [u8],
}

pub struct ZipEntry {
    pub name: String,
    pub data: Vec<u8>,
}

pub struct ZipInfo {
    pub name: String,
    pub size: u64,
    pub compressed_size: u64,
    pub dir: bool,
    pub method: u16,
}

/// 把 `name` 转成安全的 ZIP 内相对路径：拒绝 `..`、绝对路径、盘符，统一斜杠。
pub fn safe_name(raw: &[u8], utf8: bool) -> Result<String, String> {
    let text = if utf8 {
        String::from_utf8(raw.to_vec())
            .map_err(|_| "压缩包含有非 UTF-8 文件名（建议用 7-Zip 以 UTF-8 重新打包）".to_owned())?
    } else {
        String::from_utf8_lossy(raw).into_owned()
    };
    let normalized = text.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') {
        return Err(format!("压缩包含有绝对路径/盘符，已拒绝：{normalized}"));
    }
    if normalized.split('/').any(|part| part == "..") {
        return Err(format!("压缩包含有越界路径 ..，已拒绝：{normalized}"));
    }
    Ok(normalized)
}

/// 流式 ZIP 写入器：逐个条目写盘，内存峰值 = 最大单文件，适合几百 MB 的服务端目录。
/// `finish()` 会把中央目录与 EOCD 补齐，返回底层 writer。
pub struct ZipWriter<W: Write> {
    inner: W,
    written: u32,
    central: Vec<(Vec<u8>, u32, u32, u32, u16, u32)>,
    compress: bool,
}

impl<W: Write> ZipWriter<W> {
    pub fn new(inner: W, compress: bool) -> Self {
        Self { inner, written: 0, central: Vec::new(), compress }
    }

    fn push(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.inner
            .write_all(bytes)
            .map_err(|error| format!("写入压缩包失败: {error}"))?;
        self.written = self
            .written
            .checked_add(bytes.len() as u32)
            .ok_or_else(|| "压缩包超过 4 GB，ZIP 格式不支持".to_owned())?;
        Ok(())
    }

    /// 目录条目请以 `/` 结尾且 data 为空。
    pub fn add(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        if self.central.len() >= u16::MAX as usize {
            return Err("文件数超过 65535，ZIP 格式不支持".into());
        }
        let name_bytes = name.as_bytes();
        if name_bytes.len() > u16::MAX as usize {
            return Err("文件名过长".into());
        }
        if data.len() > u32::MAX as usize {
            return Err("单文件超过 4 GB，ZIP 格式不支持".into());
        }
        let crc = crc32(data);
        let (method, payload): (u16, Vec<u8>) = if self.compress && !data.is_empty() {
            let packed = deflate_raw(data);
            if packed.len() < data.len() {
                (8, packed)
            } else {
                (0, data.to_vec())
            }
        } else {
            (0, data.to_vec())
        };
        let offset = self.written;

        let mut head = Vec::with_capacity(30);
        put32(&mut head, SIG_LOCAL);
        put16(&mut head, 20);
        put16(&mut head, 0x0800); // UTF-8 文件名
        put16(&mut head, method);
        put16(&mut head, DOS_TIME);
        put16(&mut head, DOS_DATE);
        put32(&mut head, crc);
        put32(&mut head, payload.len() as u32);
        put32(&mut head, data.len() as u32);
        put16(&mut head, name_bytes.len() as u16);
        put16(&mut head, 0);
        self.push(&head)?;
        self.push(name_bytes)?;
        self.push(&payload)?;
        self.central.push((
            name_bytes.to_vec(),
            crc,
            payload.len() as u32,
            data.len() as u32,
            method,
            offset,
        ));
        Ok(())
    }

    pub fn finish(mut self) -> Result<W, String> {
        let central = std::mem::take(&mut self.central);
        let central_offset = self.written;
        for (name, crc, csize, raw_size, method, offset) in &central {
            let mut head = Vec::with_capacity(46);
            put32(&mut head, SIG_CENTRAL);
            put16(&mut head, 20); // version made by
            put16(&mut head, 20); // version needed
            put16(&mut head, 0x0800);
            put16(&mut head, *method);
            put16(&mut head, DOS_TIME);
            put16(&mut head, DOS_DATE);
            put32(&mut head, *crc);
            put32(&mut head, *csize);
            put32(&mut head, *raw_size);
            put16(&mut head, name.len() as u16);
            put16(&mut head, 0); // extra
            put16(&mut head, 0); // comment
            put16(&mut head, 0); // disk start
            put16(&mut head, 0); // internal attrs
            put32(&mut head, 0); // external attrs
            put32(&mut head, *offset);
            self.push(&head)?;
            self.push(name)?;
        }
        let central_size = self.written - central_offset;
        let mut eocd = Vec::with_capacity(22);
        put32(&mut eocd, SIG_EOCD);
        put16(&mut eocd, 0);
        put16(&mut eocd, 0);
        put16(&mut eocd, central.len() as u16);
        put16(&mut eocd, central.len() as u16);
        put32(&mut eocd, central_size);
        put32(&mut eocd, central_offset);
        put16(&mut eocd, 0);
        self.push(&eocd)?;
        self.inner
            .flush()
            .map_err(|error| format!("刷新压缩包失败: {error}"))?;
        Ok(self.inner)
    }
}

/// 生成 ZIP 文件（内存版，供单元测试与小数据使用）。
/// `compress=true` 时逐条目尝试 DEFLATE，压不动自动回退 STORED。
pub fn write_zip(entries: &[ZipInput<'_>], compress: bool) -> Result<Vec<u8>, String> {
    let mut writer = ZipWriter::new(Vec::new(), compress);
    for entry in entries {
        writer.add(&entry.name, entry.data)?;
    }
    writer.finish()
}

fn find_eocd(data: &[u8]) -> Result<usize, String> {
    if data.len() < 22 {
        return Err("不是有效的 ZIP（文件太短）".into());
    }
    let lowest = data.len().saturating_sub(22 + 65535);
    for position in (lowest..=data.len() - 22).rev() {
        if le32(data, position) == SIG_EOCD {
            return Ok(position);
        }
    }
    Err("找不到 ZIP 结尾记录（EOCD），文件可能损坏或不是 ZIP".into())
}

/// 只读中央目录，返回压缩包内条目清单（不解压数据）。
pub fn list_zip(data: &[u8]) -> Result<Vec<ZipInfo>, String> {
    let eocd = find_eocd(data)?;
    checked(data, eocd, 22, "EOCD")?;
    let count = le16(data, eocd + 10) as usize;
    let cd_offset = le32(data, eocd + 16) as usize;
    if le32(data, eocd + 16) == u32::MAX {
        return Err("暂不支持 ZIP64".into());
    }
    let mut position = cd_offset;
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let head = checked(data, position, 46, "中央目录条目")?;
        if le32(head, 0) != SIG_CENTRAL {
            return Err("中央目录签名不匹配，压缩包可能已损坏".into());
        }
        let flags = le16(head, 8);
        let method = le16(head, 10);
        let compressed_size = le32(head, 20) as u64;
        let raw_size = le32(head, 24) as u64;
        let name_len = le16(head, 28) as usize;
        let extra_len = le16(head, 30) as usize;
        let comment_len = le16(head, 32) as usize;
        let name = checked(data, position + 46, name_len, "中央目录文件名")?;
        let safe = safe_name(name, flags & 0x0800 != 0)?;
        rows.push(ZipInfo {
            dir: safe.ends_with('/'),
            name: safe,
            size: raw_size,
            compressed_size,
            method,
        });
        position = position
            .checked_add(46 + name_len + extra_len + comment_len)
            .ok_or_else(|| "中央目录偏移溢出".to_owned())?;
    }
    Ok(rows)
}

/// 解开 ZIP（STORED / DEFLATE），逐条目校验 CRC32 与解压后长度。
pub fn read_zip(data: &[u8]) -> Result<Vec<ZipEntry>, String> {
    let eocd = find_eocd(data)?;
    checked(data, eocd, 22, "EOCD")?;
    let count = le16(data, eocd + 10) as usize;
    let cd_offset = le32(data, eocd + 16) as usize;
    if le32(data, eocd + 16) == u32::MAX {
        return Err("暂不支持 ZIP64".into());
    }
    let mut position = cd_offset;
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let head = checked(data, position, 46, "中央目录条目")?;
        if le32(head, 0) != SIG_CENTRAL {
            return Err("中央目录签名不匹配，压缩包可能已损坏".into());
        }
        let flags = le16(head, 8);
        let method = le16(head, 10);
        let crc = le32(head, 16);
        let compressed_size = le32(head, 20) as usize;
        let raw_size = le32(head, 24) as usize;
        let name_len = le16(head, 28) as usize;
        let extra_len = le16(head, 30) as usize;
        let comment_len = le16(head, 32) as usize;
        let local_offset = le32(head, 42) as usize;
        if compressed_size == u32::MAX as usize || raw_size == u32::MAX as usize {
            return Err("暂不支持 ZIP64（单个条目 > 4 GB）".into());
        }
        let name = checked(data, position + 46, name_len, "中央目录文件名")?;
        let safe = safe_name(name, flags & 0x0800 != 0)?;

        let local = checked(data, local_offset, 30, "本地文件头")?;
        if le32(local, 0) != SIG_LOCAL {
            return Err(format!("本地文件头签名不匹配：{safe}"));
        }
        let local_name_len = le16(local, 26) as usize;
        let local_extra_len = le16(local, 28) as usize;
        let payload_at = local_offset + 30 + local_name_len + local_extra_len;
        let payload = checked(data, payload_at, compressed_size, "压缩数据")?;

        let bytes = match method {
            0 => payload.to_vec(),
            8 => inflate_raw(payload, raw_size)?,
            other => {
                return Err(format!(
                    "不支持的压缩方法 {other}（仅支持 ZIP 存储(0) / DEFLATE(8)）：{safe}"
                ))
            }
        };
        if bytes.len() != raw_size {
            return Err(format!(
                "{safe} 解压后长度不符：期望 {raw_size}，实际 {}",
                bytes.len()
            ));
        }
        if crc32(&bytes) != crc {
            return Err(format!("{safe} CRC32 校验失败，压缩包可能已损坏"));
        }
        rows.push(ZipEntry { name: safe, data: bytes });
        position = position
            .checked_add(46 + name_len + extra_len + comment_len)
            .ok_or_else(|| "中央目录偏移溢出".to_owned())?;
    }
    Ok(rows)
}

/* ---------------- 流式解压：只读中央目录 + 逐条目 seek，避免整包进内存 ---------------- */

#[derive(Clone)]
pub struct ZipEntryMeta {
    pub name: String,
    pub method: u16,
    pub crc: u32,
    pub compressed_size: u32,
    pub size: u32,
    pub local_offset: u32,
}

/// 从已打开的 ZIP 文件读取中央目录，返回条目清单（不解压数据）。
pub fn archive_meta<R: Read + Seek>(
    reader: &mut R,
    file_len: u64,
) -> Result<Vec<ZipEntryMeta>, String> {
    if file_len < 22 {
        return Err("不是有效的 ZIP（文件太短）".into());
    }
    let tail_len = file_len.min(22 + 65535) as usize;
    reader
        .seek(SeekFrom::Start(file_len - tail_len as u64))
        .map_err(|error| format!("定位 ZIP 尾部失败: {error}"))?;
    let mut tail = vec![0u8; tail_len];
    reader
        .read_exact(&mut tail)
        .map_err(|error| format!("读取 ZIP 尾部失败: {error}"))?;
    let mut eocd = None;
    for position in (0..=tail_len - 22).rev() {
        if le32(&tail, position) == SIG_EOCD {
            eocd = Some(position);
            break;
        }
    }
    let eocd = eocd.ok_or_else(|| "找不到 ZIP 结尾记录（EOCD），文件可能损坏或不是 ZIP".to_owned())?;
    let count = le16(&tail, eocd + 10) as usize;
    let cd_size = le32(&tail, eocd + 12) as usize;
    let cd_offset = le32(&tail, eocd + 16) as u64;
    if cd_offset == u32::MAX as u64 {
        return Err("暂不支持 ZIP64".into());
    }
    reader
        .seek(SeekFrom::Start(cd_offset))
        .map_err(|error| format!("定位中央目录失败: {error}"))?;
    let mut cd = vec![0u8; cd_size];
    reader
        .read_exact(&mut cd)
        .map_err(|error| format!("读取中央目录失败: {error}"))?;

    let mut position = 0usize;
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let head = checked(&cd, position, 46, "中央目录条目")?;
        if le32(head, 0) != SIG_CENTRAL {
            return Err("中央目录签名不匹配，压缩包可能已损坏".into());
        }
        let flags = le16(head, 8);
        let method = le16(head, 10);
        let crc = le32(head, 16);
        let compressed_size = le32(head, 20);
        let size = le32(head, 24);
        let name_len = le16(head, 28) as usize;
        let extra_len = le16(head, 30) as usize;
        let comment_len = le16(head, 32) as usize;
        let local_offset = le32(head, 42);
        if compressed_size == u32::MAX || size == u32::MAX {
            return Err("暂不支持 ZIP64（单个条目 > 4 GB）".into());
        }
        let name = checked(&cd, position + 46, name_len, "中央目录文件名")?;
        let safe = safe_name(name, flags & 0x0800 != 0)?;
        rows.push(ZipEntryMeta {
            name: safe,
            method,
            crc,
            compressed_size,
            size,
            local_offset,
        });
        position = position
            .checked_add(46 + name_len + extra_len + comment_len)
            .ok_or_else(|| "中央目录偏移溢出".to_owned())?;
    }
    Ok(rows)
}

/// 按条目元信息 seek 到对应位置，取出并校验一个条目（CRC32 + 长度）。
pub fn extract_from<R: Read + Seek>(
    reader: &mut R,
    meta: &ZipEntryMeta,
) -> Result<Vec<u8>, String> {
    reader
        .seek(SeekFrom::Start(meta.local_offset as u64))
        .map_err(|error| format!("定位条目失败: {error}"))?;
    let mut local = [0u8; 30];
    reader
        .read_exact(&mut local)
        .map_err(|error| format!("读取本地文件头失败: {error}"))?;
    if le32(&local, 0) != SIG_LOCAL {
        return Err(format!("本地文件头签名不匹配：{}", meta.name));
    }
    let name_len = le16(&local, 26) as u64;
    let extra_len = le16(&local, 28) as u64;
    let payload_at = meta.local_offset as u64 + 30 + name_len + extra_len;
    reader
        .seek(SeekFrom::Start(payload_at))
        .map_err(|error| format!("定位压缩数据失败: {error}"))?;
    let mut payload = vec![0u8; meta.compressed_size as usize];
    reader
        .read_exact(&mut payload)
        .map_err(|error| format!("读取压缩数据失败: {error}"))?;
    let bytes = match meta.method {
        0 => payload,
        8 => inflate_raw(&payload, meta.size as usize)?,
        other => {
            return Err(format!(
                "不支持的压缩方法 {other}（仅支持 ZIP 存储(0) / DEFLATE(8)）：{}",
                meta.name
            ))
        }
    };
    if bytes.len() != meta.size as usize {
        return Err(format!(
            "{} 解压后长度不符：期望 {}，实际 {}",
            meta.name,
            meta.size,
            bytes.len()
        ));
    }
    if crc32(&bytes) != meta.crc {
        return Err(format!("{} CRC32 校验失败，压缩包可能已损坏", meta.name));
    }
    Ok(bytes)
}

/// 供面板展示：把条目清单折叠成「顶层目录 / 文件数 / 总大小」摘要。
pub fn summarize(infos: &[ZipInfo]) -> BTreeMap<String, (usize, u64)> {
    let mut result: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for info in infos {
        let top = info.name.split('/').next().unwrap_or("").to_owned();
        let entry = result.entry(top).or_insert((0, 0));
        if !info.dir {
            entry.0 += 1;
        }
        entry.1 += info.size;
    }
    result
}

/* ---------------- 单元测试：PC 上 `rustc --test src/zip.rs` 可直接跑 ---------------- */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_known_vector() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
    }

    fn sample(size: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(size);
        let mut x: u32 = 0x1234_5678;
        for i in 0..size {
            // 70% 是高度可压缩的重复段，30% 是伪随机段
            if (i / 97) % 10 < 7 {
                out.push(b'A' + ((i / 13) % 26) as u8);
            } else {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                out.push((x >> 24) as u8);
            }
        }
        out
    }

    #[test]
    fn deflate_inflate_roundtrip() {
        for size in [0usize, 1, 2, 3, 17, 255, 4096, 70_000] {
            let original = sample(size);
            let packed = deflate_raw(&original);
            let restored = inflate_raw(&packed, size).unwrap();
            assert_eq!(restored, original, "size={size}");
        }
    }

    #[test]
    fn deflate_beats_stored_on_repetitive_data() {
        let original = vec![b'Z'; 200_000];
        let packed = deflate_raw(&original);
        assert!(
            packed.len() < original.len() / 10,
            "packed={} original={}",
            packed.len(),
            original.len()
        );
        assert_eq!(inflate_raw(&packed, original.len()).unwrap(), original);
    }

    #[test]
    fn zip_stored_roundtrip() {
        let inputs = vec![
            ZipInput { name: "hello.txt".into(), data: b"Hello, MC Node!" },
            ZipInput { name: "libs/a.jar".into(), data: b"PK\x03\x04fake-jar-bytes" },
            ZipInput { name: "libs/".into(), data: b"" },
            ZipInput { name: "中文目录/说明.txt".into(), data: "压缩与解压".as_bytes() },
        ];
        let bytes = write_zip(&inputs, false).unwrap();
        let rows = read_zip(&bytes).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].name, "hello.txt");
        assert_eq!(rows[0].data, b"Hello, MC Node!");
        assert_eq!(rows[2].name, "libs/");
        assert_eq!(rows[3].name, "中文目录/说明.txt");
        assert_eq!(list_zip(&bytes).unwrap().len(), 4);
    }

    #[test]
    fn zip_deflate_roundtrip_with_fallback() {
        let big = sample(120_000);
        let incompressible = {
            let mut x: u32 = 7;
            let mut v = Vec::with_capacity(20_000);
            for _ in 0..20_000 {
                x = x.wrapping_mul(2_264_549_771).wrapping_add(1);
                v.push((x >> 24) as u8);
            }
            v
        };
        let inputs = vec![
            ZipInput { name: "compressible.bin".into(), data: &big },
            ZipInput { name: "random.bin".into(), data: &incompressible },
        ];
        let bytes = write_zip(&inputs, true).unwrap();
        let infos = list_zip(&bytes).unwrap();
        assert_eq!(infos[0].method, 8, "可压缩条目应走 DEFLATE");
        assert_eq!(infos[1].method, 0, "压不动的条目应回退 STORED");
        let rows = read_zip(&bytes).unwrap();
        assert_eq!(rows[0].data, big);
        assert_eq!(rows[1].data, incompressible);
    }

    #[test]
    fn rejects_zip_slip() {
        assert!(safe_name(b"../evil.txt", true).is_err());
        assert!(safe_name(b"a/../../evil.txt", true).is_err());
        assert!(safe_name(b"/etc/passwd", true).is_err());
        assert!(safe_name(b"C:\\Windows\\x", false).is_err());
        assert_eq!(safe_name(b"a\\b/c.txt", true).unwrap(), "a/b/c.txt");
    }

    #[test]
    fn rejects_truncated_zip() {
        assert!(read_zip(b"not a zip").is_err());
        let good = write_zip(&[ZipInput { name: "a".into(), data: b"x" }], false).unwrap();
        assert!(read_zip(&good[..good.len() - 5]).is_err());
    }

    #[test]
    fn streaming_writer_and_extractor() {
        let inputs: Vec<(String, Vec<u8>)> = vec![
            ("a.txt".into(), b"alpha".to_vec()),
            ("libs/big.bin".into(), vec![b'Q'; 150_000]),
            ("libs/".into(), Vec::new()),
            ("中文/说明.txt".into(), "流式解压".as_bytes().to_vec()),
        ];
        let mut writer = ZipWriter::<Vec<u8>>::new(Vec::new(), true);
        for (name, data) in &inputs {
            writer.add(name, data).unwrap();
        }
        let bytes = writer.finish().unwrap();
        let mut cursor = std::io::Cursor::new(bytes.clone());
        let metas = archive_meta(&mut cursor, bytes.len() as u64).unwrap();
        assert_eq!(metas.len(), inputs.len());
        for (meta, (name, data)) in metas.iter().zip(inputs.iter()) {
            assert_eq!(meta.name, *name);
            let got = extract_from(&mut cursor, meta).unwrap();
            assert_eq!(&got, data);
        }
        assert!(
            metas.iter().any(|m| m.method == 8),
            "大文件应被真正压缩（method=8）"
        );
        assert_eq!(read_zip(&bytes).unwrap().len(), inputs.len());
    }
}
