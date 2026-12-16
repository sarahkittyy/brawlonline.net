//! zlib's deflate at level 9 as Chromium's zlib gives it (Node 20.19's `zlib.deflateSync(data, { level: 9 })`),
//! byte for byte.
//!
//! Chromium's zlib (1.3.0.1-motley) does not give
//! stock zlib's bytes: strings go into the hash table under a hash of four bytes
//! (`(value * 66521 + 66521) >> 16`, contrib/optimizations/insert_string.h) where stock zlib rolls
//! one over three, so other matches are found. No Rust deflate crate gives these bytes (flate2's
//! backends are miniz_oxide, zlib-rs and stock zlib), and a PNG the launcher writes keeps the bytes
//! earlier launcher versions wrote into the asset cache. So this is that deflate: Chromium 132's
//! third_party/zlib deflate.c (deflate_slow, longest_match, fill_window) and trees.c, for the one
//! configuration png.rs uses: level 9, the default strategy, a 32 KiB window, memLevel 8, the zlib
//! wrapper, the whole input in one call. The hash is plain arithmetic, so the bytes are the same on
//! every little-endian CPU.
//!
//! The window is kept as the C code keeps it (twice the window size, slid by copying the upper half
//! down), because the four-byte hash of the last strings of the input reads one byte past the
//! input's end: whatever the window held there.
//!
//! Checked by tests/golden/deflate.json (sizes and SHA-256 of that deflate's output for inputs from a
//! fixed seed).
//!
//! zlib is Copyright (C) 1995-2024 Jean-loup Gailly and Mark Adler (zlib licence); Chromium's
//! changes are Copyright The Chromium Authors (BSD).

const W_BITS: u32 = 15;
const W_SIZE: usize = 1 << W_BITS;
const W_MASK: usize = W_SIZE - 1;
const WINDOW_PADDING: usize = 8;
const WINDOW_SIZE: usize = 2 * W_SIZE;
const HASH_BITS: u32 = 15;
const HASH_SIZE: usize = 1 << HASH_BITS;
const HASH_MASK: u32 = HASH_SIZE as u32 - 1;
const MIN_MATCH: u32 = 3;
const MAX_MATCH: u32 = 258;
const MIN_LOOKAHEAD: u32 = MAX_MATCH + MIN_MATCH + 1;
const MAX_DIST: u32 = W_SIZE as u32 - MIN_LOOKAHEAD;
const WIN_INIT: usize = MAX_MATCH as usize;
const TOO_FAR: u32 = 4096;
/// memLevel 8: 1 << (memLevel + 6).
const LIT_BUFSIZE: usize = 1 << 14;
const SYM_END: usize = LIT_BUFSIZE - 1;

// Level 9 of the configuration table.
const GOOD_MATCH: u32 = 32;
const MAX_LAZY_MATCH: u32 = 258;
const NICE_MATCH: u32 = 258;
const MAX_CHAIN_LENGTH: u32 = 4096;

const MAX_BITS: usize = 15;
const BL_CODES: usize = 19;
const D_CODES: usize = 30;
const LITERALS: usize = 256;
const LENGTH_CODES: usize = 29;
const L_CODES: usize = LITERALS + 1 + LENGTH_CODES;
const HEAP_SIZE: usize = 2 * L_CODES + 1;
const MAX_BL_BITS: usize = 7;
const END_BLOCK: usize = 256;
const REP_3_6: usize = 16;
const REPZ_3_10: usize = 17;
const REPZ_11_138: usize = 18;

const EXTRA_LBITS: [u8; LENGTH_CODES] =
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const EXTRA_DBITS: [u8; D_CODES] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
const EXTRA_BLBITS: [u8; BL_CODES] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 3, 7];
const BL_ORDER: [usize; BL_CODES] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// zlib's `ct_data`: two unions, frequency or code, and parent or bit length.
#[derive(Clone, Copy, Default)]
struct Ct {
    /// `Freq` / `Code`.
    fc: u16,
    /// `Dad` / `Len`.
    dl: u16,
}

/// tr_static_init's tables.
struct Static {
    ltree: [Ct; L_CODES + 2],
    dtree: [Ct; D_CODES],
    dist_code: [u8; 512],
    length_code: [u8; 256],
    base_length: [u32; LENGTH_CODES],
    base_dist: [u32; D_CODES],
}

fn bi_reverse(mut code: u32, mut len: u32) -> u32 {
    let mut res = 0u32;
    loop {
        res |= code & 1;
        code >>= 1;
        res <<= 1;
        len -= 1;
        if len == 0 {
            break;
        }
    }
    res >> 1
}

fn gen_codes(tree: &mut [Ct], max_code: usize, bl_count: &[u16; MAX_BITS + 1]) {
    let mut next_code = [0u16; MAX_BITS + 1];
    let mut code = 0u32;
    for bits in 1..=MAX_BITS {
        code = (code + bl_count[bits - 1] as u32) << 1;
        next_code[bits] = code as u16;
    }
    for item in tree.iter_mut().take(max_code + 1) {
        let len = item.dl as usize;
        if len == 0 {
            continue;
        }
        item.fc = bi_reverse(next_code[len] as u32, len as u32) as u16;
        next_code[len] = next_code[len].wrapping_add(1);
    }
}

fn static_tables() -> &'static Static {
    use std::sync::OnceLock;
    static TABLES: OnceLock<Box<Static>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut s = Box::new(Static {
            ltree: [Ct::default(); L_CODES + 2],
            dtree: [Ct::default(); D_CODES],
            dist_code: [0; 512],
            length_code: [0; 256],
            base_length: [0; LENGTH_CODES],
            base_dist: [0; D_CODES],
        });
        let mut length = 0usize;
        let mut code = 0usize;
        while code < LENGTH_CODES - 1 {
            s.base_length[code] = length as u32;
            for _ in 0..(1usize << EXTRA_LBITS[code]) {
                s.length_code[length] = code as u8;
                length += 1;
            }
            code += 1;
        }
        s.length_code[length - 1] = code as u8;
        let mut dist = 0usize;
        code = 0;
        while code < 16 {
            s.base_dist[code] = dist as u32;
            for _ in 0..(1usize << EXTRA_DBITS[code]) {
                s.dist_code[dist] = code as u8;
                dist += 1;
            }
            code += 1;
        }
        dist >>= 7;
        while code < D_CODES {
            s.base_dist[code] = (dist << 7) as u32;
            for _ in 0..(1usize << (EXTRA_DBITS[code] - 7)) {
                s.dist_code[256 + dist] = code as u8;
                dist += 1;
            }
            code += 1;
        }
        let mut bl_count = [0u16; MAX_BITS + 1];
        let mut n = 0usize;
        while n <= 143 {
            s.ltree[n].dl = 8;
            n += 1;
            bl_count[8] += 1;
        }
        while n <= 255 {
            s.ltree[n].dl = 9;
            n += 1;
            bl_count[9] += 1;
        }
        while n <= 279 {
            s.ltree[n].dl = 7;
            n += 1;
            bl_count[7] += 1;
        }
        while n <= 287 {
            s.ltree[n].dl = 8;
            n += 1;
            bl_count[8] += 1;
        }
        gen_codes(&mut s.ltree, L_CODES + 1, &bl_count);
        for n in 0..D_CODES {
            s.dtree[n].dl = 5;
            s.dtree[n].fc = bi_reverse(n as u32, 5) as u16;
        }
        s
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Which {
    L,
    D,
    Bl,
}

struct State<'a> {
    input: &'a [u8],
    next_in: usize,
    out: Vec<u8>,

    window: Vec<u8>,
    prev: Vec<u16>,
    head: Vec<u16>,
    high_water: usize,

    strstart: u32,
    block_start: i64,
    lookahead: u32,
    insert: u32,
    match_length: u32,
    prev_length: u32,
    match_start: u32,
    prev_match: u32,
    match_available: bool,

    d_buf: Vec<u16>,
    l_buf: Vec<u8>,
    sym_next: usize,

    dyn_ltree: [Ct; HEAP_SIZE],
    dyn_dtree: [Ct; 2 * D_CODES + 1],
    bl_tree: [Ct; 2 * BL_CODES + 1],
    l_max_code: i32,
    d_max_code: i32,
    bl_max_code: i32,
    bl_count: [u16; MAX_BITS + 1],
    heap: [i32; 2 * L_CODES + 1],
    heap_len: usize,
    heap_max: usize,
    depth: [u8; 2 * L_CODES + 1],
    opt_len: u64,
    static_len: u64,

    bi_buf: u64,
    bi_valid: u32,
}

impl<'a> State<'a> {
    fn new(input: &'a [u8]) -> Self {
        let mut s = State {
            input,
            next_in: 0,
            out: Vec::with_capacity(input.len() / 2 + 64),
            window: vec![0; 2 * (W_SIZE + WINDOW_PADDING)],
            prev: vec![0; W_SIZE],
            head: vec![0; HASH_SIZE],
            high_water: 0,
            strstart: 0,
            block_start: 0,
            lookahead: 0,
            insert: 0,
            match_length: MIN_MATCH - 1,
            prev_length: MIN_MATCH - 1,
            match_start: 0,
            prev_match: 0,
            match_available: false,
            d_buf: vec![0; LIT_BUFSIZE],
            l_buf: vec![0; LIT_BUFSIZE],
            sym_next: 0,
            dyn_ltree: [Ct::default(); HEAP_SIZE],
            dyn_dtree: [Ct::default(); 2 * D_CODES + 1],
            bl_tree: [Ct::default(); 2 * BL_CODES + 1],
            l_max_code: 0,
            d_max_code: 0,
            bl_max_code: 0,
            bl_count: [0; MAX_BITS + 1],
            heap: [0; 2 * L_CODES + 1],
            heap_len: 0,
            heap_max: 0,
            depth: [0; 2 * L_CODES + 1],
            opt_len: 0,
            static_len: 0,
            bi_buf: 0,
            bi_valid: 0,
        };
        s.init_block();
        s
    }

    // ------------------------------------------------------------------ deflate.c

    fn avail_in(&self) -> usize {
        self.input.len() - self.next_in
    }

    fn insert_string(&mut self, str: u32) -> u32 {
        let p = str as usize;
        let value = u32::from_le_bytes([self.window[p], self.window[p + 1], self.window[p + 2], self.window[p + 3]]);
        let ins_h = ((value.wrapping_mul(66521).wrapping_add(66521)) >> 16) & HASH_MASK;
        let ret = self.head[ins_h as usize];
        self.prev[p & W_MASK] = ret;
        self.head[ins_h as usize] = str as u16;
        ret as u32
    }

    fn slide_hash(&mut self) {
        let wsize = W_SIZE as u16;
        for m in self.head.iter_mut() {
            *m = if *m >= wsize { *m - wsize } else { 0 };
        }
        for m in self.prev.iter_mut() {
            *m = if *m >= wsize { *m - wsize } else { 0 };
        }
    }

    fn fill_window(&mut self) {
        let wsize = W_SIZE as u32;
        loop {
            let mut more = (WINDOW_SIZE as u32).wrapping_sub(self.lookahead).wrapping_sub(self.strstart);
            if self.strstart >= wsize + MAX_DIST {
                let n = W_SIZE - more as usize;
                self.window.copy_within(W_SIZE..W_SIZE + n, 0);
                self.match_start = self.match_start.wrapping_sub(wsize);
                self.strstart -= wsize;
                self.block_start -= wsize as i64;
                if self.insert > self.strstart {
                    self.insert = self.strstart;
                }
                self.slide_hash();
                more += wsize;
            }
            if self.avail_in() == 0 {
                break;
            }
            // read_buf
            let at = (self.strstart + self.lookahead) as usize;
            let n = self.avail_in().min(more as usize);
            self.window[at..at + n].copy_from_slice(&self.input[self.next_in..self.next_in + n]);
            self.next_in += n;
            self.lookahead += n as u32;

            // Chromium's hash reads four bytes.
            if self.lookahead + self.insert > MIN_MATCH {
                let mut str = self.strstart - self.insert;
                while self.insert != 0 {
                    self.insert_string(str);
                    str += 1;
                    self.insert -= 1;
                    if self.lookahead + self.insert <= MIN_MATCH {
                        break;
                    }
                }
            }
            if !(self.lookahead < MIN_LOOKAHEAD && self.avail_in() != 0) {
                break;
            }
        }

        if self.high_water < WINDOW_SIZE {
            let curr = (self.strstart + self.lookahead) as usize;
            if self.high_water < curr {
                let init = (WINDOW_SIZE - curr).min(WIN_INIT);
                self.window[curr..curr + init].fill(0);
                self.high_water = curr + init;
            } else if self.high_water < curr + WIN_INIT {
                let init = (curr + WIN_INIT - self.high_water).min(WINDOW_SIZE - self.high_water);
                self.window[self.high_water..self.high_water + init].fill(0);
                self.high_water += init;
            }
        }
    }

    fn longest_match(&mut self, mut cur_match: u32) -> u32 {
        let mut chain_length = MAX_CHAIN_LENGTH;
        let scan = self.strstart as usize;
        let mut best_len = self.prev_length as usize;
        let mut nice_match = NICE_MATCH;
        let limit = if self.strstart > MAX_DIST { self.strstart - MAX_DIST } else { 0 };
        let strend = scan + MAX_MATCH as usize;
        let w = &self.window;
        let mut scan_end1 = w[scan + best_len - 1];
        let mut scan_end = w[scan + best_len];
        if self.prev_length >= GOOD_MATCH {
            chain_length >>= 2;
        }
        if nice_match > self.lookahead {
            nice_match = self.lookahead;
        }
        loop {
            let m = cur_match as usize;
            if w[m + best_len] == scan_end && w[m + best_len - 1] == scan_end1 && w[m] == w[scan] && w[m + 1] == w[scan + 1]
            {
                // Bytes 0 and 1 are the same; byte 2 is taken to be (the strings share a hash), and
                // the comparison goes on from byte 3, as the C code's.
                let mut s = scan + 2;
                let mut mm = m + 2;
                while s < strend {
                    s += 1;
                    mm += 1;
                    if w[s] != w[mm] {
                        break;
                    }
                }
                let len = MAX_MATCH as usize - (strend - s);
                if len > best_len {
                    self.match_start = cur_match;
                    best_len = len;
                    if len as u32 >= nice_match {
                        break;
                    }
                    scan_end1 = w[scan + best_len - 1];
                    scan_end = w[scan + best_len];
                }
            }
            cur_match = self.prev[cur_match as usize & W_MASK] as u32;
            if cur_match <= limit {
                break;
            }
            chain_length -= 1;
            if chain_length == 0 {
                break;
            }
        }
        (best_len as u32).min(self.lookahead)
    }

    fn tally_lit(&mut self, c: u8) -> bool {
        self.d_buf[self.sym_next] = 0;
        self.l_buf[self.sym_next] = c;
        self.sym_next += 1;
        self.dyn_ltree[c as usize].fc = self.dyn_ltree[c as usize].fc.wrapping_add(1);
        self.sym_next == SYM_END
    }

    fn tally_dist(&mut self, distance: u32, length: u32) -> bool {
        let st = static_tables();
        let len = length as u8;
        let mut dist = distance as u16;
        self.d_buf[self.sym_next] = dist;
        self.l_buf[self.sym_next] = len;
        self.sym_next += 1;
        dist = dist.wrapping_sub(1);
        let lc = st.length_code[len as usize] as usize + LITERALS + 1;
        self.dyn_ltree[lc].fc = self.dyn_ltree[lc].fc.wrapping_add(1);
        let dc = d_code(st, dist as usize);
        self.dyn_dtree[dc].fc = self.dyn_dtree[dc].fc.wrapping_add(1);
        self.sym_next == SYM_END
    }

    fn flush_block(&mut self, last: bool) {
        let stored_len = (self.strstart as i64 - self.block_start) as u64;
        let buf = if self.block_start >= 0 { Some(self.block_start as usize) } else { None };
        self.tr_flush_block(buf, stored_len, last);
        self.block_start = self.strstart as i64;
    }

    fn deflate_slow(&mut self) {
        loop {
            if self.lookahead < MIN_LOOKAHEAD {
                self.fill_window();
                if self.lookahead == 0 {
                    break;
                }
            }
            let mut hash_head = 0u32;
            if self.lookahead >= MIN_MATCH {
                hash_head = self.insert_string(self.strstart);
            }
            self.prev_length = self.match_length;
            self.prev_match = self.match_start;
            self.match_length = MIN_MATCH - 1;

            if hash_head != 0 && self.prev_length < MAX_LAZY_MATCH && self.strstart - hash_head <= MAX_DIST {
                self.match_length = self.longest_match(hash_head);
                if self.match_length <= 5
                    && self.match_length == MIN_MATCH
                    && self.strstart.wrapping_sub(self.match_start) > TOO_FAR
                {
                    self.match_length = MIN_MATCH - 1;
                }
            }
            if self.prev_length >= MIN_MATCH && self.match_length <= self.prev_length {
                let max_insert = (self.strstart + self.lookahead).wrapping_sub(MIN_MATCH);
                let bflush =
                    self.tally_dist(self.strstart - 1 - self.prev_match, self.prev_length - MIN_MATCH);
                self.lookahead -= self.prev_length - 1;
                self.prev_length -= 2;
                loop {
                    self.strstart += 1;
                    if self.strstart <= max_insert {
                        self.insert_string(self.strstart);
                    }
                    self.prev_length -= 1;
                    if self.prev_length == 0 {
                        break;
                    }
                }
                self.match_available = false;
                self.match_length = MIN_MATCH - 1;
                self.strstart += 1;
                if bflush {
                    self.flush_block(false);
                }
            } else if self.match_available {
                let bflush = self.tally_lit(self.window[self.strstart as usize - 1]);
                if bflush {
                    self.flush_block(false);
                }
                self.strstart += 1;
                self.lookahead -= 1;
            } else {
                self.match_available = true;
                self.strstart += 1;
                self.lookahead -= 1;
            }
        }
        if self.match_available {
            self.tally_lit(self.window[self.strstart as usize - 1]);
            self.match_available = false;
        }
        self.insert = if self.strstart < MIN_MATCH - 1 { self.strstart } else { MIN_MATCH - 1 };
        self.flush_block(true);
    }

    // ------------------------------------------------------------------ trees.c

    fn send_bits(&mut self, value: u32, length: u32) {
        self.bi_buf |= (value as u64) << self.bi_valid;
        self.bi_valid += length;
        while self.bi_valid >= 16 {
            self.out.push(self.bi_buf as u8);
            self.out.push((self.bi_buf >> 8) as u8);
            self.bi_buf >>= 16;
            self.bi_valid -= 16;
        }
    }

    fn bi_windup(&mut self) {
        if self.bi_valid > 8 {
            self.out.push(self.bi_buf as u8);
            self.out.push((self.bi_buf >> 8) as u8);
        } else if self.bi_valid > 0 {
            self.out.push(self.bi_buf as u8);
        }
        self.bi_buf = 0;
        self.bi_valid = 0;
    }

    fn init_block(&mut self) {
        for n in 0..L_CODES {
            self.dyn_ltree[n].fc = 0;
        }
        for n in 0..D_CODES {
            self.dyn_dtree[n].fc = 0;
        }
        for n in 0..BL_CODES {
            self.bl_tree[n].fc = 0;
        }
        self.dyn_ltree[END_BLOCK].fc = 1;
        self.opt_len = 0;
        self.static_len = 0;
        self.sym_next = 0;
    }

    fn tree(&mut self, which: Which) -> &mut [Ct] {
        match which {
            Which::L => &mut self.dyn_ltree,
            Which::D => &mut self.dyn_dtree,
            Which::Bl => &mut self.bl_tree,
        }
    }

    fn smaller(&self, tree: &[Ct], n: usize, m: usize) -> bool {
        tree[n].fc < tree[m].fc || (tree[n].fc == tree[m].fc && self.depth[n] <= self.depth[m])
    }

    fn pqdownheap(&mut self, which: Which, mut k: usize) {
        let v = self.heap[k];
        let mut j = k << 1;
        while j <= self.heap_len {
            if j < self.heap_len && self.smaller_in(which, self.heap[j + 1] as usize, self.heap[j] as usize) {
                j += 1;
            }
            if self.smaller_in(which, v as usize, self.heap[j] as usize) {
                break;
            }
            self.heap[k] = self.heap[j];
            k = j;
            j <<= 1;
        }
        self.heap[k] = v;
    }

    fn smaller_in(&self, which: Which, n: usize, m: usize) -> bool {
        let tree: &[Ct] = match which {
            Which::L => &self.dyn_ltree,
            Which::D => &self.dyn_dtree,
            Which::Bl => &self.bl_tree,
        };
        self.smaller(tree, n, m)
    }

    fn gen_bitlen(&mut self, which: Which, max_code: i32) {
        let st = static_tables();
        let (extra, base, max_length): (&[u8], usize, usize) = match which {
            Which::L => (&EXTRA_LBITS, LITERALS + 1, MAX_BITS),
            Which::D => (&EXTRA_DBITS, 0, MAX_BITS),
            Which::Bl => (&EXTRA_BLBITS, 0, MAX_BL_BITS),
        };
        let mut overflow = 0i32;
        self.bl_count = [0; MAX_BITS + 1];
        let heap = self.heap;
        let heap_max = self.heap_max;
        let mut opt_len = self.opt_len;
        let mut static_len = self.static_len;
        let mut bl_count = self.bl_count;
        let tree = self.tree(which);
        tree[heap[heap_max] as usize].dl = 0;
        let mut h = heap_max + 1;
        while h < HEAP_SIZE {
            let n = heap[h] as usize;
            let mut bits = tree[tree[n].dl as usize].dl as usize + 1;
            if bits > max_length {
                bits = max_length;
                overflow += 1;
            }
            tree[n].dl = bits as u16;
            h += 1;
            if n as i32 > max_code {
                continue;
            }
            bl_count[bits] += 1;
            let mut xbits = 0usize;
            if n >= base {
                xbits = extra[n - base] as usize;
            }
            let f = tree[n].fc as u64;
            opt_len = opt_len.wrapping_add(f * (bits + xbits) as u64);
            match which {
                Which::L => static_len = static_len.wrapping_add(f * (st.ltree[n].dl as usize + xbits) as u64),
                Which::D => static_len = static_len.wrapping_add(f * (st.dtree[n].dl as usize + xbits) as u64),
                Which::Bl => {}
            }
        }
        if overflow != 0 {
            loop {
                let mut bits = max_length - 1;
                while bl_count[bits] == 0 {
                    bits -= 1;
                }
                bl_count[bits] -= 1;
                bl_count[bits + 1] += 2;
                bl_count[max_length] -= 1;
                overflow -= 2;
                if overflow <= 0 {
                    break;
                }
            }
            let mut bits = max_length;
            while bits != 0 {
                let mut n = bl_count[bits];
                while n != 0 {
                    h -= 1;
                    let m = heap[h] as usize;
                    if m as i32 > max_code {
                        continue;
                    }
                    if tree[m].dl as usize != bits {
                        opt_len = opt_len
                            .wrapping_add((bits as u64).wrapping_sub(tree[m].dl as u64).wrapping_mul(tree[m].fc as u64));
                        tree[m].dl = bits as u16;
                    }
                    n -= 1;
                }
                bits -= 1;
            }
        }
        self.opt_len = opt_len;
        self.static_len = static_len;
        self.bl_count = bl_count;
    }

    fn build_tree(&mut self, which: Which) {
        let st = static_tables();
        let elems = match which {
            Which::L => L_CODES,
            Which::D => D_CODES,
            Which::Bl => BL_CODES,
        };
        let mut max_code: i32 = -1;
        self.heap_len = 0;
        self.heap_max = HEAP_SIZE;
        for n in 0..elems {
            if self.tree(which)[n].fc != 0 {
                self.heap_len += 1;
                self.heap[self.heap_len] = n as i32;
                max_code = n as i32;
                self.depth[n] = 0;
            } else {
                self.tree(which)[n].dl = 0;
            }
        }
        while self.heap_len < 2 {
            let node = if max_code < 2 {
                max_code += 1;
                max_code
            } else {
                0
            } as usize;
            self.heap_len += 1;
            self.heap[self.heap_len] = node as i32;
            self.tree(which)[node].fc = 1;
            self.depth[node] = 0;
            self.opt_len = self.opt_len.wrapping_sub(1);
            match which {
                Which::L => self.static_len = self.static_len.wrapping_sub(st.ltree[node].dl as u64),
                Which::D => self.static_len = self.static_len.wrapping_sub(st.dtree[node].dl as u64),
                Which::Bl => {}
            }
        }
        match which {
            Which::L => self.l_max_code = max_code,
            Which::D => self.d_max_code = max_code,
            Which::Bl => self.bl_max_code = max_code,
        }
        let mut n = self.heap_len / 2;
        while n >= 1 {
            self.pqdownheap(which, n);
            n -= 1;
        }
        let mut node = elems;
        loop {
            // pqremove
            let n = self.heap[1] as usize;
            self.heap[1] = self.heap[self.heap_len];
            self.heap_len -= 1;
            self.pqdownheap(which, 1);
            let m = self.heap[1] as usize;
            self.heap_max -= 1;
            self.heap[self.heap_max] = n as i32;
            self.heap_max -= 1;
            self.heap[self.heap_max] = m as i32;
            let depth = self.depth[n].max(self.depth[m]).wrapping_add(1);
            let tree = self.tree(which);
            tree[node].fc = tree[n].fc.wrapping_add(tree[m].fc);
            tree[n].dl = node as u16;
            tree[m].dl = node as u16;
            self.depth[node] = depth;
            self.heap[1] = node as i32;
            node += 1;
            self.pqdownheap(which, 1);
            if self.heap_len < 2 {
                break;
            }
        }
        self.heap_max -= 1;
        self.heap[self.heap_max] = self.heap[1];
        self.gen_bitlen(which, max_code);
        let bl_count = self.bl_count;
        gen_codes(self.tree(which), max_code.max(0) as usize, &bl_count);
    }

    fn scan_tree(&mut self, which: Which, max_code: i32) {
        let tree: Vec<Ct> = match which {
            Which::L => {
                self.dyn_ltree[(max_code + 1) as usize].dl = 0xffff;
                self.dyn_ltree.to_vec()
            }
            _ => {
                self.dyn_dtree[(max_code + 1) as usize].dl = 0xffff;
                self.dyn_dtree.to_vec()
            }
        };
        let mut prevlen: i32 = -1;
        let mut nextlen = tree[0].dl as i32;
        let mut count = 0u16;
        let (mut max_count, mut min_count) = (7, 4);
        if nextlen == 0 {
            max_count = 138;
            min_count = 3;
        }
        for n in 0..=max_code as usize {
            let curlen = nextlen;
            nextlen = tree[n + 1].dl as i32;
            count += 1;
            if count < max_count && curlen == nextlen {
                continue;
            } else if count < min_count {
                let f = &mut self.bl_tree[curlen as usize].fc;
                *f = f.wrapping_add(count);
            } else if curlen != 0 {
                if curlen != prevlen {
                    self.bl_tree[curlen as usize].fc = self.bl_tree[curlen as usize].fc.wrapping_add(1);
                }
                self.bl_tree[REP_3_6].fc = self.bl_tree[REP_3_6].fc.wrapping_add(1);
            } else if count <= 10 {
                self.bl_tree[REPZ_3_10].fc = self.bl_tree[REPZ_3_10].fc.wrapping_add(1);
            } else {
                self.bl_tree[REPZ_11_138].fc = self.bl_tree[REPZ_11_138].fc.wrapping_add(1);
            }
            count = 0;
            prevlen = curlen;
            if nextlen == 0 {
                max_count = 138;
                min_count = 3;
            } else if curlen == nextlen {
                max_count = 6;
                min_count = 3;
            } else {
                max_count = 7;
                min_count = 4;
            }
        }
    }

    fn send_code(&mut self, c: usize, tree: &[Ct]) {
        self.send_bits(tree[c].fc as u32, tree[c].dl as u32);
    }

    fn send_tree(&mut self, which: Which, max_code: i32) {
        let tree: Vec<Ct> = match which {
            Which::L => self.dyn_ltree.to_vec(),
            _ => self.dyn_dtree.to_vec(),
        };
        let bl = self.bl_tree;
        let mut prevlen: i32 = -1;
        let mut nextlen = tree[0].dl as i32;
        let mut count = 0i32;
        let (mut max_count, mut min_count) = (7, 4);
        if nextlen == 0 {
            max_count = 138;
            min_count = 3;
        }
        for n in 0..=max_code as usize {
            let curlen = nextlen;
            nextlen = tree[n + 1].dl as i32;
            count += 1;
            if count < max_count && curlen == nextlen {
                continue;
            } else if count < min_count {
                loop {
                    self.send_code(curlen as usize, &bl);
                    count -= 1;
                    if count == 0 {
                        break;
                    }
                }
            } else if curlen != 0 {
                if curlen != prevlen {
                    self.send_code(curlen as usize, &bl);
                    count -= 1;
                }
                self.send_code(REP_3_6, &bl);
                self.send_bits((count - 3) as u32, 2);
            } else if count <= 10 {
                self.send_code(REPZ_3_10, &bl);
                self.send_bits((count - 3) as u32, 3);
            } else {
                self.send_code(REPZ_11_138, &bl);
                self.send_bits((count - 11) as u32, 7);
            }
            count = 0;
            prevlen = curlen;
            if nextlen == 0 {
                max_count = 138;
                min_count = 3;
            } else if curlen == nextlen {
                max_count = 6;
                min_count = 3;
            } else {
                max_count = 7;
                min_count = 4;
            }
        }
    }

    fn build_bl_tree(&mut self) -> usize {
        self.scan_tree(Which::L, self.l_max_code);
        self.scan_tree(Which::D, self.d_max_code);
        self.build_tree(Which::Bl);
        let mut max_blindex = BL_CODES - 1;
        while max_blindex >= 3 {
            if self.bl_tree[BL_ORDER[max_blindex]].dl != 0 {
                break;
            }
            max_blindex -= 1;
        }
        self.opt_len = self.opt_len.wrapping_add(3 * (max_blindex as u64 + 1) + 5 + 5 + 4);
        max_blindex
    }

    fn send_all_trees(&mut self, lcodes: usize, dcodes: usize, blcodes: usize) {
        self.send_bits((lcodes - 257) as u32, 5);
        self.send_bits((dcodes - 1) as u32, 5);
        self.send_bits((blcodes - 4) as u32, 4);
        for rank in 0..blcodes {
            self.send_bits(self.bl_tree[BL_ORDER[rank]].dl as u32, 3);
        }
        self.send_tree(Which::L, lcodes as i32 - 1);
        self.send_tree(Which::D, dcodes as i32 - 1);
    }

    fn compress_block(&mut self, ltree: &[Ct], dtree: &[Ct]) {
        let st = static_tables();
        let mut sx = 0usize;
        if self.sym_next != 0 {
            loop {
                let mut dist = self.d_buf[sx] as u32;
                let mut lc = self.l_buf[sx] as u32;
                sx += 1;
                if dist == 0 {
                    self.send_code(lc as usize, ltree);
                } else {
                    let code = st.length_code[lc as usize] as usize;
                    self.send_code(code + LITERALS + 1, ltree);
                    let extra = EXTRA_LBITS[code] as u32;
                    if extra != 0 {
                        lc -= st.base_length[code];
                        self.send_bits(lc, extra);
                    }
                    dist -= 1;
                    let code = d_code(st, dist as usize);
                    self.send_code(code, dtree);
                    let extra = EXTRA_DBITS[code] as u32;
                    if extra != 0 {
                        dist -= st.base_dist[code];
                        self.send_bits(dist, extra);
                    }
                }
                if sx >= self.sym_next {
                    break;
                }
            }
        }
        self.send_code(END_BLOCK, ltree);
    }

    fn tr_flush_block(&mut self, buf: Option<usize>, stored_len: u64, last: bool) {
        let st = static_tables();
        self.build_tree(Which::L);
        self.build_tree(Which::D);
        let max_blindex = self.build_bl_tree();
        let mut opt_lenb = (self.opt_len.wrapping_add(3 + 7)) >> 3;
        let static_lenb = (self.static_len.wrapping_add(3 + 7)) >> 3;
        if static_lenb <= opt_lenb {
            opt_lenb = static_lenb;
        }
        let last_bit = last as u32;
        if stored_len + 4 <= opt_lenb && buf.is_some() {
            // _tr_stored_block
            let start = buf.expect("checked");
            self.send_bits(last_bit, 3);
            self.bi_windup();
            let len = stored_len as u16;
            self.out.extend_from_slice(&len.to_le_bytes());
            self.out.extend_from_slice(&(!len).to_le_bytes());
            let block = self.window[start..start + stored_len as usize].to_vec();
            self.out.extend_from_slice(&block);
        } else if static_lenb == opt_lenb {
            self.send_bits((1 << 1) + last_bit, 3);
            self.compress_block(&st.ltree, &st.dtree);
        } else {
            self.send_bits((2 << 1) + last_bit, 3);
            self.send_all_trees(
                (self.l_max_code + 1) as usize,
                (self.d_max_code + 1) as usize,
                max_blindex + 1,
            );
            let ltree = self.dyn_ltree;
            let dtree = self.dyn_dtree;
            self.compress_block(&ltree, &dtree);
        }
        self.init_block();
        if last {
            self.bi_windup();
        }
    }
}

fn d_code(st: &Static, dist: usize) -> usize {
    if dist < 256 {
        st.dist_code[dist] as usize
    } else {
        st.dist_code[256 + (dist >> 7)] as usize
    }
}

/// zlib's adler32.
pub fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

/// `zlib.deflateSync(data, { level: 9 })`: a zlib stream (header, deflate data, Adler-32).
pub fn deflate_sync_level9(data: &[u8]) -> Vec<u8> {
    let mut s = State::new(data);
    // The header: deflate with a 32 KiB window, level flags 3 (levels 7 to 9), no dictionary.
    s.out.push(0x78);
    s.out.push(0xda);
    s.deflate_slow();
    let adler = adler32(data);
    s.out.extend_from_slice(&adler.to_be_bytes());
    s.out
}
