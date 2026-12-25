use std::{sync::Mutex, time::Instant};

use rtc::rtp::packet::Packet;
use tokio::sync::broadcast;
use uuid::Uuid;

pub(super) const OPUS_CLOCK_RATE: u32 = 48_000;

/// One Opus stream for a user in a channel, shared by all of their sessions.
pub(super) struct VoiceMicrophone {
    packets: broadcast::Sender<Packet>,
    state: Mutex<MicrophoneState>,
}

impl VoiceMicrophone {
    pub(super) fn new() -> Self {
        // A slow listener can skip old packets without delaying the speaker.
        let (packets, _) = broadcast::channel(32);
        Self {
            packets,
            state: Mutex::default(),
        }
    }

    pub(super) fn subscribe(&self) -> broadcast::Receiver<Packet> {
        self.packets.subscribe()
    }

    pub(super) fn select(&self, unmuted_sessions: impl Iterator<Item = (Uuid, bool)>) {
        let mut state = self.state.lock().unwrap();
        let current = state.input.as_ref().map(|input| input.id);
        // Prefer a speaking session. With equal activity, keep the current input.
        let selected = unmuted_sessions
            .max_by_key(|(id, speaking)| (*speaking, Some(*id) == current))
            .map(|(id, _)| id);
        if selected != current {
            state.input = selected.map(|id| MicrophoneInput { id, offsets: None });
        }
    }

    pub(super) fn publish(&self, input_id: Uuid, mut packet: Packet) {
        let mut state = self.state.lock().unwrap();
        if !state.rewrite(input_id, &mut packet) {
            return;
        }
        // Extension IDs are negotiated independently for each peer.
        packet.header.extension = false;
        packet.header.extension_profile = 0;
        packet.header.extensions.clear();
        packet.header.extensions_padding = 0;
        let _ = self.packets.send(packet);
    }
}

#[derive(Default)]
struct MicrophoneState {
    input: Option<MicrophoneInput>,
    latest: Option<PublishedPacket>,
}

struct MicrophoneInput {
    id: Uuid,
    offsets: Option<RtpOffsets>,
}

struct RtpOffsets {
    first_sequence: i64,
    sequence: u16,
    timestamp: u32,
}

struct PublishedPacket {
    sequence: i64,
    timestamp: u32,
    sent_at: Instant,
}

impl MicrophoneState {
    fn rewrite(&mut self, input_id: Uuid, packet: &mut Packet) -> bool {
        let Some(input) = self.input.as_mut().filter(|input| input.id == input_id) else {
            return false;
        };
        let now = Instant::now();
        let header = &mut packet.header;
        // Each microphone starts with its own sequence and timestamp. Shift them
        // into the existing stream when switching, keeping gaps within an input.
        let offsets = input.offsets.get_or_insert_with(|| {
            let first_sequence = self
                .latest
                .as_ref()
                .map_or(i64::from(header.sequence_number), |latest| {
                    latest.sequence + 1
                });
            let timestamp = self.latest.as_ref().map_or(header.timestamp, |latest| {
                let elapsed = now.duration_since(latest.sent_at).as_micros();
                let samples = (elapsed * u128::from(OPUS_CLOCK_RATE) / 1_000_000) as u32;
                latest
                    .timestamp
                    .wrapping_add(samples.max(OPUS_CLOCK_RATE / 50))
            });
            RtpOffsets {
                first_sequence,
                sequence: (first_sequence as u16).wrapping_sub(header.sequence_number),
                timestamp: timestamp.wrapping_sub(header.timestamp),
            }
        });
        let sequence_number = header.sequence_number.wrapping_add(offsets.sequence);
        // Unwrap around the latest packet so late packets can keep their order,
        // while packets older than this input cannot reuse a former input's index.
        let sequence = self
            .latest
            .as_ref()
            .map_or(offsets.first_sequence, |latest| {
                latest.sequence
                    + i64::from(sequence_number.wrapping_sub(latest.sequence as u16) as i16)
            });
        if sequence < offsets.first_sequence {
            return false;
        }
        header.sequence_number = sequence_number;
        header.timestamp = header.timestamp.wrapping_add(offsets.timestamp);
        if self
            .latest
            .as_ref()
            .is_none_or(|latest| sequence > latest.sequence)
        {
            self.latest = Some(PublishedPacket {
                sequence,
                timestamp: header.timestamp,
                sent_at: now,
            });
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn microphone_switch_preserves_rtp_wraparound_and_packet_order() {
        let microphone = VoiceMicrophone::new();
        let mut listener = microphone.subscribe();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let send = |input_id, sequence_number, timestamp| {
            let mut packet = Packet::default();
            packet.header.sequence_number = sequence_number;
            packet.header.timestamp = timestamp;
            microphone.publish(input_id, packet);
        };
        microphone.select([(first, true)].into_iter());
        send(first, u16::MAX, 90_000);
        assert_eq!(
            listener.try_recv().unwrap().header.sequence_number,
            u16::MAX
        );

        microphone.select([(second, true)].into_iter());
        send(first, 0, 90_960);
        send(second, 77, 12_000);
        let switched = listener.try_recv().unwrap().header;
        assert_eq!(switched.sequence_number, 0);
        assert!(switched.timestamp >= 90_960);

        send(second, 76, 11_040);
        send(second, 79, 13_920);
        send(second, 78, 12_960);
        let newer = listener.try_recv().unwrap().header;
        let reordered = listener.try_recv().unwrap().header;
        assert_eq!(newer.sequence_number, 2);
        assert_eq!(reordered.sequence_number, 1);
        assert_eq!(reordered.timestamp, switched.timestamp + 960);
        assert!(listener.try_recv().is_err());
    }
}
