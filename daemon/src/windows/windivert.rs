use std::ffi::c_void;
use std::mem::size_of;

pub const WINDIVERT_LAYER_NETWORK: i32 = 0;
pub const WINDIVERT_LAYER_FLOW: i32 = 2;

pub const WINDIVERT_EVENT_FLOW_ESTABLISHED: u8 = 1;
pub const WINDIVERT_EVENT_FLOW_DELETED: u8 = 2;

pub const WINDIVERT_FLAG_SNIFF: u64 = 0x0001;
pub const WINDIVERT_FLAG_RECV_ONLY: u64 = 0x0004;

pub const WINDIVERT_SHUTDOWN_BOTH: i32 = 0x3;

pub const WINDIVERT_PARAM_QUEUE_LENGTH: i32 = 0;
pub const WINDIVERT_PARAM_QUEUE_TIME: i32 = 1;
pub const WINDIVERT_PARAM_QUEUE_SIZE: i32 = 2;

pub const INVALID_WD_HANDLE: isize = -1;

#[repr(C)]
#[derive(Copy, Clone, Default)]
pub struct WinDivertDataFlow {
    pub endpoint_id: u64,
    pub parent_endpoint_id: u64,
    pub process_id: u32,
    pub local_addr: [u32; 4],
    pub remote_addr: [u32; 4],
    pub local_port: u16,
    pub remote_port: u16,
    pub protocol: u8,
    pub _pad: [u8; 7],
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct WinDivertAddress {
    pub timestamp: i64,
    pub bitfields: u32,
    pub reserved2: u32,
    pub data: [u8; 64],
}

const _: () = {
    assert!(size_of::<WinDivertDataFlow>() == 64);
    assert!(size_of::<WinDivertAddress>() == 80);
};

impl Default for WinDivertAddress {
    fn default() -> Self {
        Self {
            timestamp: 0,
            bitfields: 0,
            reserved2: 0,
            data: [0u8; 64],
        }
    }
}

impl WinDivertAddress {
    pub fn event(&self) -> u8 {
        ((self.bitfields >> 8) & 0xFF) as u8
    }

    pub fn outbound(&self) -> bool {
        ((self.bitfields >> 17) & 0x1) != 0
    }

    pub fn ipv6(&self) -> bool {
        ((self.bitfields >> 20) & 0x1) != 0
    }

    pub fn flow(&self) -> WinDivertDataFlow {
        unsafe { std::ptr::read_unaligned(self.data.as_ptr() as *const WinDivertDataFlow) }
    }
}

#[link(name = "WinDivert")]
extern "C" {
    pub fn WinDivertOpen(filter: *const i8, layer: i32, priority: i16, flags: u64) -> isize;
    pub fn WinDivertRecv(
        handle: isize,
        p_packet: *mut c_void,
        packet_len: u32,
        p_recv_len: *mut u32,
        p_addr: *mut WinDivertAddress,
    ) -> i32;
    pub fn WinDivertSend(
        handle: isize,
        p_packet: *const c_void,
        packet_len: u32,
        p_send_len: *mut u32,
        p_addr: *const WinDivertAddress,
    ) -> i32;
    pub fn WinDivertShutdown(handle: isize, how: i32) -> i32;
    pub fn WinDivertClose(handle: isize) -> i32;
    pub fn WinDivertSetParam(handle: isize, param: i32, value: u64) -> i32;
}

/// Zero-allocation IPv4/IPv6 TCP/UDP header parser.
/// Returns `(protocol, local_port, is_pure_tcp_control_or_ack)`.
/// For inbound packets, `local_port` is the destination port; for outbound, the source port.
/// Pure TCP packets with zero payload (ACK / SYN / FIN / RST) return `true` so throttling
/// one direction never starves reverse-direction flow control.
pub fn parse_packet_local_port(packet: &[u8], outbound: bool, ipv6: bool) -> Option<(u8, u16, bool)> {
    let (proto, ip_hdr_len, total_len) = if !ipv6 {
        if packet.len() < 20 {
            return None;
        }
        let version = packet[0] >> 4;
        if version != 4 {
            return None;
        }
        let ihl = ((packet[0] & 0x0F) as usize) * 4;
        if ihl < 20 || packet.len() < ihl {
            return None;
        }
        let tot = u16::from_be_bytes([packet[2], packet[3]]) as usize;
        let effective_len = if tot >= ihl && tot <= packet.len() {
            tot
        } else {
            packet.len()
        };
        (packet[9], ihl, effective_len)
    } else {
        if packet.len() < 40 {
            return None;
        }
        let version = packet[0] >> 4;
        if version != 6 {
            return None;
        }
        let payload_len = u16::from_be_bytes([packet[4], packet[5]]) as usize;
        let effective_len = (40 + payload_len).min(packet.len());
        (packet[6], 40usize, effective_len)
    };

    let l4 = &packet[ip_hdr_len..];
    match proto {
        6 => {
            if l4.len() < 20 {
                return None;
            }
            let src_port = u16::from_be_bytes([l4[0], l4[1]]);
            let dst_port = u16::from_be_bytes([l4[2], l4[3]]);
            let data_offset = ((l4[12] >> 4) as usize) * 4;
            let local_port = if outbound { src_port } else { dst_port };
            let tcp_payload = total_len.saturating_sub(ip_hdr_len + data_offset.max(20));
            Some((6, local_port, tcp_payload == 0))
        }
        17 => {
            if l4.len() < 8 {
                return None;
            }
            let src_port = u16::from_be_bytes([l4[0], l4[1]]);
            let dst_port = u16::from_be_bytes([l4[2], l4[3]]);
            let local_port = if outbound { src_port } else { dst_port };
            Some((17, local_port, false))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ipv4_tcp_ack_and_data() {
        let mut pkt = vec![0u8; 40];
        pkt[0] = 0x45; // v4, IHL=5 (20B)
        pkt[2..4].copy_from_slice(&40u16.to_be_bytes());
        pkt[9] = 6; // TCP
        pkt[20..22].copy_from_slice(&443u16.to_be_bytes());
        pkt[22..24].copy_from_slice(&54321u16.to_be_bytes());
        pkt[32] = 0x50; // data offset = 5 (20B)

        assert_eq!(parse_packet_local_port(&pkt, false, false), Some((6, 54321, true)));
        assert_eq!(parse_packet_local_port(&pkt, true, false), Some((6, 443, true)));

        pkt.extend_from_slice(&[1, 2, 3, 4]);
        pkt[2..4].copy_from_slice(&44u16.to_be_bytes());
        assert_eq!(parse_packet_local_port(&pkt, false, false), Some((6, 54321, false)));
    }

    #[test]
    fn parses_ipv6_udp() {
        let mut pkt = vec![0u8; 48];
        pkt[0] = 0x60; // v6
        pkt[4..6].copy_from_slice(&8u16.to_be_bytes());
        pkt[6] = 17; // UDP
        pkt[40..42].copy_from_slice(&60000u16.to_be_bytes());
        pkt[42..44].copy_from_slice(&53u16.to_be_bytes());

        assert_eq!(parse_packet_local_port(&pkt, true, true), Some((17, 60000, false)));
        assert_eq!(parse_packet_local_port(&pkt, false, true), Some((17, 53, false)));
    }
}
