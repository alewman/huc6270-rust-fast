// SPDX-License-Identifier: MIT
//! The Rust side of the lockstep: run a case script on this crate and print its trace, line for
//! line as `scripts/ref_trace.py` prints the reference's (the script format is documented there).
//!
//!     huc6270-trace CASE.txt

use std::env;
use std::fmt::Write as _;
use std::fs;

use huc6270::{Vdc, VdcOptions};

fn crc32(words: &[u16]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for word in words {
        for byte in word.to_le_bytes() {
            crc ^= byte as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
    }
    !crc
}

struct Raster {
    line: i64,
    frame: i64,
    next_line: i64,
    row_end: Option<i64>,
    row_of: (i64, i64),
    divider: i64,
    frame_lines: i64,
}

impl Raster {
    fn new_line(&mut self, vdc: &mut Vdc, at: i64) {
        vdc.catch_up(at);
        self.row_of = (self.frame, self.line);
        self.row_end = Some(at + vdc.hsync_clocks);
        self.line += 1;
        if self.line == self.frame_lines {
            self.line = 0;
            self.frame += 1;
        }
        self.next_line = at + vdc.line_clocks;
        vdc.hsync(at, self.divider);
        if self.line == self.frame_lines - 3 {
            vdc.vsync();
        }
    }

    fn end_row(&mut self, vdc: &mut Vdc, at: i64, out: &mut String) {
        vdc.catch_up(at - 1);
        let row = vdc.pixel_row((vdc.line_clocks / self.divider) as usize);
        let _ = writeln!(
            out,
            "row {} {} {:08x} irq={} st={:02x}",
            self.row_of.0,
            self.row_of.1,
            crc32(&row),
            vdc.irq1() as u8,
            vdc.status
        );
        self.row_end = None;
    }

    fn run_to(&mut self, vdc: &mut Vdc, target: i64, out: &mut String) {
        loop {
            let (line_at, row_at, vdc_at) = (self.next_line, self.row_end, vdc.next_event());
            if let Some(row_at) =
                row_at.filter(|&r| r <= target && r <= line_at && vdc_at.is_none_or(|v| r <= v))
            {
                self.end_row(vdc, row_at, out);
            } else if line_at <= target && vdc_at.is_none_or(|v| line_at <= v) {
                self.new_line(vdc, line_at);
            } else if let Some(v) = vdc_at.filter(|&v| v <= target) {
                vdc.catch_up(v);
            } else {
                break;
            }
        }
        vdc.catch_up(target);
    }
}

fn main() {
    let path = env::args().nth(1).expect("usage: huc6270-trace CASE.txt");
    let text = fs::read_to_string(&path).expect("read the case");
    let ops: Vec<Vec<&str>> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split_whitespace().collect())
        .collect();
    let cfg = &ops[0];
    assert_eq!(cfg[0], "config");
    let num = |s: &str| s.parse::<i64>().expect("a number");
    let options = VdcOptions {
        line_clocks: num(cfg[1]),
        hsync_clocks: num(cfg[2]),
        port_width: num(cfg[3]) as u8,
        raw_pixels: num(cfg[4]) != 0,
    };
    let vblank_dots = if cfg[5] == "none" {
        None
    } else {
        Some(num(cfg[5]))
    };
    let (dma_resumes, divider, frame_lines) = (num(cfg[6]) != 0, num(cfg[7]), num(cfg[8]));
    let mut vdc = Vdc::with_options(None, vblank_dots, dma_resumes, options);
    for op in &ops[1..] {
        if op[0] == "v" {
            vdc.vram[num(op[1]) as usize] = num(op[2]) as u16;
        }
    }
    let mut out = String::new();
    let mut raster = Raster {
        line: 0,
        frame: 0,
        next_line: vdc.line_clocks,
        row_end: None,
        row_of: (0, 0),
        divider,
        frame_lines,
    };
    vdc.hsync(0, divider);
    let mut now = 0i64;
    for op in &ops[1..] {
        let kind = op[0];
        if kind == "v" {
            continue;
        }
        now += num(op[op.len() - 1]);
        raster.run_to(&mut vdc, now, &mut out);
        vdc.take_hold();
        if kind == "run" {
            continue;
        }
        let port = num(op[1]) as u32;
        match kind {
            "w" => vdc.write(port, num(op[2]) as u8, now),
            "W" => vdc.write16(port, num(op[2]) as u16, now),
            "r" => {
                let value = vdc.read(port, now);
                let held = vdc.take_hold();
                let _ = writeln!(out, "read {port} {value:02x} at {now} held {held}");
                now += held;
                continue;
            }
            "R" => {
                let value = vdc.read16(port, now);
                let held = vdc.take_hold();
                let _ = writeln!(out, "read16 {port} {value:04x} at {now} held {held}");
                now += held;
                continue;
            }
            _ => panic!("unknown command {kind}"),
        }
        let held = vdc.take_hold();
        if held != 0 {
            let _ = writeln!(out, "{kind} {port} at {now} held {held}");
        }
        now += held;
    }
    let regs: Vec<String> = vdc.regs.value.iter().map(|v| format!("{v:04x}")).collect();
    let _ = writeln!(
        out,
        "end vram {:08x} sat {:08x} regs {} sel {} buf {:04x} latch {:02x} st {:02x} bsy {}",
        crc32(&vdc.vram),
        crc32(&vdc.sat),
        regs.join(","),
        vdc.regs.select,
        vdc.regs.read_buffer,
        vdc.regs.write_latch,
        vdc.status,
        vdc.bsy() as u8
    );
    print!("{out}");
}
