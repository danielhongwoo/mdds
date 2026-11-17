//! 테스트용 pcap 읽기. 저장소의 캡처에서 UDP 페이로드를 프레임 번호와 함께 꺼낸다.
//!
//! 다루는 것은 이 저장소의 캡처가 쓰는 형식뿐이다: 리틀 엔디안 classic pcap (pcapng 아님),
//! Ethernet II, IPv4, UDP. IP 단편화는 다시 조립한다 (large-sample).
//! 프레임 번호는 Wireshark와 같이 1부터 세고, 조립한 데이터그램은 마지막 조각의 번호를 쓴다.

#![allow(dead_code)]

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::Path;

use mdds_cdr::{CdrDeserialize, CdrError, CdrReader, CdrSerialize, CdrWriter};

/// UDP 데이터그램 하나.
#[derive(Debug, Clone)]
pub struct Datagram {
    /// Wireshark의 프레임 번호.
    pub frame: usize,
    pub src: Ipv4Addr,
    pub dst: Ipv4Addr,
    pub src_port: u16,
    pub dst_port: u16,
    pub payload: Vec<u8>,
}

impl Datagram {
    pub fn is_rtps(&self) -> bool {
        self.payload.starts_with(b"RTPS")
    }
}

/// `captures/cyclone-fastdds/<name>.pcap`의 UDP 데이터그램 전부.
pub fn read_capture(name: &str) -> Vec<Datagram> {
    read_capture_in("cyclone-fastdds", name)
}

/// `captures/mdds-mdds/<name>.pcap`의 UDP 데이터그램 전부 (chapter8, mdds끼리).
pub fn read_mdds_capture(name: &str) -> Vec<Datagram> {
    read_capture_in("mdds-mdds", name)
}

/// `captures/<dir>/<name>.pcap`의 UDP 데이터그램 전부.
///
/// 캡처 디렉터리는 이 crate에서 위로 올라가며 찾는다. 저장소의 `crates/`, 독자의 `my-code/`,
/// chapter의 `code/` 어디에서 실행해도 같은 캡처를 읽기 위해서다.
fn read_capture_in(dir: &str, name: &str) -> Vec<Datagram> {
    let file = format!("captures/{dir}/{name}.pcap");
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|dir| dir.join(&file))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("{file}을 찾을 수 없다"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    read_pcap(&bytes)
}

/// `captures/cyclone-fastdds/<name>.pcap`의 프레임마다 캡처 시작부터 흐른 시간
/// (Wireshark의 `frame.time_relative`). 인덱스 0이 프레임 1이다 (chapter9에서 더함).
pub fn read_capture_times(name: &str) -> Vec<std::time::Duration> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../captures/cyclone-fastdds")
        .join(format!("{name}.pcap"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    // pcap 레코드 헤더: ts_sec 4, ts_usec 4, incl_len 4, orig_len 4 (마이크로초 해상도)
    let mut times = Vec::new();
    let mut pos = 24;
    while pos < bytes.len() {
        let at = std::time::Duration::from_secs(u64::from(u32_le(&bytes[pos..])))
            + std::time::Duration::from_micros(u64::from(u32_le(&bytes[pos + 4..])));
        times.push(at);
        pos += 16 + u32_le(&bytes[pos + 8..]) as usize;
    }
    let start = times[0];
    times.into_iter().map(|t| t - start).collect()
}

/// 캡처에서 프레임 번호가 `frame`인 데이터그램.
pub fn frame(datagrams: &[Datagram], frame: usize) -> &Datagram {
    datagrams
        .iter()
        .find(|d| d.frame == frame)
        .unwrap_or_else(|| panic!("프레임 {frame}은 UDP 데이터그램이 아니다"))
}

fn u16_le(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

fn u32_le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn u16_be(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn read_pcap(bytes: &[u8]) -> Vec<Datagram> {
    assert_eq!(
        u32_le(&bytes[0..4]),
        0xa1b2_c3d4,
        "리틀 엔디안 pcap이 아니다"
    );
    assert_eq!(u32_le(&bytes[20..24]), 1, "링크 계층이 Ethernet이 아니다");

    let mut datagrams = Vec::new();
    // (src, dst, IP id) -> (조각 오프셋, 조각 바이트) 목록과 전체 길이
    let mut fragments: HashMap<(Ipv4Addr, Ipv4Addr, u16), Reassembly> = HashMap::new();
    let mut pos = 24;
    let mut frame = 0;
    while pos < bytes.len() {
        frame += 1;
        let captured = u32_le(&bytes[pos + 8..pos + 12]) as usize;
        let original = u32_le(&bytes[pos + 12..pos + 16]) as usize;
        assert_eq!(captured, original, "프레임 {frame}이 잘려서 캡처됐다");
        let packet = &bytes[pos + 16..pos + 16 + captured];
        pos += 16 + captured;

        // Ethernet II: dst 6, src 6, EtherType 2
        if u16_be(&packet[12..14]) != 0x0800 {
            continue;
        }
        let ip = &packet[14..];
        let header_len = usize::from(ip[0] & 0x0f) * 4;
        let total_len = usize::from(u16_be(&ip[2..4]));
        if ip[9] != 17 {
            continue;
        }
        let id = u16_be(&ip[4..6]);
        let flags_and_offset = u16_be(&ip[6..8]);
        let more_fragments = flags_and_offset & 0x2000 != 0;
        let offset = usize::from(flags_and_offset & 0x1fff) * 8;
        let src = Ipv4Addr::new(ip[12], ip[13], ip[14], ip[15]);
        let dst = Ipv4Addr::new(ip[16], ip[17], ip[18], ip[19]);
        let data = &ip[header_len..total_len];

        let udp = if !more_fragments && offset == 0 {
            data.to_vec()
        } else {
            let entry = fragments.entry((src, dst, id)).or_default();
            entry.parts.push((offset, data.to_vec()));
            if !more_fragments {
                entry.total = Some(offset + data.len());
            }
            let Some(udp) = entry.assemble() else {
                continue;
            };
            fragments.remove(&(src, dst, id));
            udp
        };
        // UDP: src port 2, dst port 2, length 2, checksum 2
        let udp_len = usize::from(u16_be(&udp[4..6]));
        assert_eq!(
            udp_len,
            udp.len(),
            "프레임 {frame}의 UDP 길이가 맞지 않는다"
        );
        datagrams.push(Datagram {
            frame,
            src,
            dst,
            src_port: u16_be(&udp[0..2]),
            dst_port: u16_be(&udp[2..4]),
            payload: udp[8..].to_vec(),
        });
    }
    assert!(fragments.is_empty(), "조립하지 못한 IP 조각이 남았다");
    datagrams
}

#[derive(Default)]
struct Reassembly {
    parts: Vec<(usize, Vec<u8>)>,
    total: Option<usize>,
}

impl Reassembly {
    /// 조각이 다 모였으면 이어 붙인 IP 페이로드.
    fn assemble(&mut self) -> Option<Vec<u8>> {
        let total = self.total?;
        if self.parts.iter().map(|(_, data)| data.len()).sum::<usize>() != total {
            return None;
        }
        self.parts.sort_by_key(|(offset, _)| *offset);
        let mut out = Vec::with_capacity(total);
        for (offset, data) in &self.parts {
            assert_eq!(*offset, out.len(), "IP 조각이 겹치거나 비었다");
            out.extend_from_slice(data);
        }
        Some(out)
    }
}

/// OMG 상호운용 테스트의 ShapeType (dds-rtps 526dc56e `srcC/shape.idl`).
/// chapter6의 `mdds-cdr/tests/shape_type.rs`와 같은 손 구현이다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeType {
    pub color: String,
    pub x: i32,
    pub y: i32,
    pub shapesize: i32,
    pub additional_payload_size: Vec<u8>,
}

impl CdrSerialize for ShapeType {
    fn serialize(&self, w: &mut CdrWriter) -> Result<(), CdrError> {
        w.write(&self.color)?;
        w.write(&self.x)?;
        w.write(&self.y)?;
        w.write(&self.shapesize)?;
        w.write(&self.additional_payload_size)
    }
}

impl CdrDeserialize for ShapeType {
    fn deserialize(r: &mut CdrReader<'_>) -> Result<Self, CdrError> {
        Ok(ShapeType {
            color: r.read()?,
            x: r.read()?,
            y: r.read()?,
            shapesize: r.read()?,
            additional_payload_size: r.read()?,
        })
    }
}
