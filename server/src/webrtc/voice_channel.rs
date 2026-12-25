use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fmt,
    sync::{Arc, Weak},
};

use rtc::{
    peer_connection::configuration::media_engine::MIME_TYPE_OPUS,
    rtp::packet::Packet,
    rtp_transceiver::rtp_sender::{
        RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters,
        RtpCodecKind,
    },
};
use tokio::{
    sync::{Mutex, RwLock, broadcast, mpsc},
    task::JoinHandle,
};
use uuid::Uuid;
use webrtc::{
    media_stream::{
        MediaStreamTrack,
        track_local::{TrackLocal, static_rtp::TrackLocalStaticRTP},
        track_remote::{TrackRemote, TrackRemoteEvent},
    },
    peer_connection::{
        MediaEngine, PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler,
        RTCBundlePolicy, RTCConfigurationBuilder, RTCIceCandidateInit, RTCIceServer,
        RTCPeerConnectionIceEvent, RTCSessionDescription, Registry, register_default_interceptors,
    },
    rtp_transceiver::{RTCRtpTransceiverDirection, RTCRtpTransceiverInit, RtpTransceiver},
};

use crate::config::VoiceConfig;

use super::{
    microphone::{OPUS_CLOCK_RATE, VoiceMicrophone},
    signaling::{VoiceConnectionStatePayload, VoiceIceCandidatePayload, VoiceOfferPayload},
    turn::ice_servers_from_config,
};

const OPUS_PAYLOAD_TYPE: u8 = 111;

struct VoiceSession {
    peer_connection: Arc<dyn PeerConnection>,
    user_id: String,
    channel: VoiceChannelRef,
    signaling: VoiceSignalingContext,
    is_muted: bool,
    is_deafened: bool,
    is_speaking: bool,
    microphone: Arc<VoiceMicrophone>,
    microphone_id: Uuid,
    outgoing: BTreeMap<String, ForwardedTrack>,
    offers: mpsc::UnboundedSender<VoiceOfferPayload>,
    awaiting_answer: bool,
}

// Hand-written because `dyn PeerConnection` has no `Debug` impl.
impl fmt::Debug for VoiceSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceSession")
            .field("user_id", &self.user_id)
            .field("channel", &self.channel)
            .field("signaling", &self.signaling)
            .field("is_muted", &self.is_muted)
            .field("is_deafened", &self.is_deafened)
            .field("is_speaking", &self.is_speaking)
            .finish_non_exhaustive()
    }
}

struct ForwardedTrack {
    source: Weak<VoiceMicrophone>,
    transceiver: Arc<dyn RtpTransceiver>,
    relay: JoinHandle<()>,
}

impl Drop for ForwardedTrack {
    fn drop(&mut self) {
        self.relay.abort();
    }
}

/// Hands ICE candidates to signaling and microphone packets to the listeners.
struct VoiceEventHandler {
    guild_slug: String,
    channel_slug: String,
    candidates: mpsc::UnboundedSender<VoiceIceCandidatePayload>,
    microphone: Arc<VoiceMicrophone>,
    microphone_id: Uuid,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for VoiceEventHandler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        let candidate = match event.candidate.to_json() {
            Ok(candidate) => candidate.candidate,
            Err(error) => {
                tracing::warn!(%error, "Skipping a voice ICE candidate that cannot be serialized");
                return;
            }
        };
        // Sending only fails once nobody listens for candidates any more.
        let _ = self.candidates.send(VoiceIceCandidatePayload {
            guild_slug: self.guild_slug.clone(),
            channel_slug: self.channel_slug.clone(),
            candidate,
            // webrtc reports an empty mid, which matches no media section. The
            // index is enough: every media section is bundled onto the first.
            sdp_mid: None,
            sdp_mline_index: Some(0),
        });
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        let microphone = self.microphone.clone();
        let microphone_id = self.microphone_id;
        tokio::spawn(async move {
            while let Some(event) = track.poll().await {
                if let TrackRemoteEvent::OnRtpPacket(packet) = event {
                    microphone.publish(microphone_id, packet);
                }
            }
        });
    }
}

#[derive(Debug)]
pub struct SignalingStart {
    /// Carries no candidates; they follow through `candidates`.
    pub offer: VoiceOfferPayload,
    /// The server's ICE candidates in the order they are gathered. The client
    /// must get the offer first. Ends when the session closes.
    pub candidates: mpsc::UnboundedReceiver<VoiceIceCandidatePayload>,
    pub offers: mpsc::UnboundedReceiver<VoiceOfferPayload>,
    pub connection_state: VoiceConnectionStatePayload,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceParticipantState {
    pub user_id: String,
    pub is_muted: bool,
    pub is_deafened: bool,
    pub is_speaking: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceParticipantStateUpdate {
    pub is_muted: bool,
    pub is_deafened: bool,
    pub is_speaking: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct VoiceChannelRef {
    pub guild_id: String,
    pub channel_id: String,
}

// Keep the slugs that each client joined with throughout the session.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct VoiceSignalingContext {
    pub guild_slug: String,
    pub channel_slug: String,
}

pub struct VoiceConnectionTarget {
    pub connection_id: String,
    pub user_id: String,
    pub signaling: VoiceSignalingContext,
}

pub type DisconnectedVoiceSessions = BTreeMap<(String, VoiceSignalingContext), Vec<String>>;

type VoiceSessions = BTreeMap<String, VoiceSession>;

#[derive(Debug)]
pub struct VoiceRuntime {
    config: VoiceConfig,
    // Serialize roster changes and offers. RTP forwarding does not take this lock.
    sessions: Mutex<VoiceSessions>,
    // A revocation must see any session whose join already passed authorization.
    pub(crate) session_access: RwLock<()>,
}

impl VoiceRuntime {
    pub fn new(config: VoiceConfig) -> Self {
        Self {
            config,
            sessions: Mutex::default(),
            session_access: RwLock::new(()),
        }
    }

    /// Opens a voice session and returns its offer without waiting for ICE
    /// gathering: every local address asks the STUN server on its own, and one
    /// that cannot reach it takes seconds to give up.
    pub async fn start_signaling(
        &self,
        connection_id: &str,
        user_id: &str,
        guild_slug: &str,
        channel_slug: &str,
        guild_id: &str,
        channel_id: &str,
    ) -> Result<SignalingStart, String> {
        let mut sessions = self.sessions.lock().await;
        let key = session_key(connection_id, guild_slug, channel_slug);
        let prefix = format!("{connection_id}:");
        // A newly created guild or channel can reuse an active session's slugs.
        let replaced = sessions
            .iter()
            .filter(|(id, session)| {
                **id == key || (id.starts_with(&prefix) && session.channel.guild_id == guild_id)
            })
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in replaced {
            close_session(&mut sessions, &id).await;
        }
        let (candidate_tx, candidates) = mpsc::unbounded_channel();
        let (offer_tx, offers) = mpsc::unbounded_channel();
        let channel = VoiceChannelRef {
            guild_id: guild_id.to_string(),
            channel_id: channel_id.to_string(),
        };
        let microphone = sessions
            .values()
            .find(|session| session.channel == channel && session.user_id == user_id)
            .map(|session| session.microphone.clone())
            .unwrap_or_else(|| Arc::new(VoiceMicrophone::new()));
        let microphone_id = Uuid::new_v4();
        let peer_connection = create_peer_connection(
            ice_servers_from_config(&self.config),
            VoiceEventHandler {
                guild_slug: guild_slug.to_string(),
                channel_slug: channel_slug.to_string(),
                candidates: candidate_tx,
                microphone: microphone.clone(),
                microphone_id,
            },
        )
        .await?;
        let mut session = VoiceSession {
            peer_connection,
            user_id: user_id.to_string(),
            channel: channel.clone(),
            signaling: VoiceSignalingContext {
                guild_slug: guild_slug.to_string(),
                channel_slug: channel_slug.to_string(),
            },
            is_muted: false,
            is_deafened: false,
            is_speaking: false,
            microphone: microphone.clone(),
            microphone_id,
            outgoing: BTreeMap::new(),
            offers: offer_tx,
            awaiting_answer: false,
        };
        let offer = match session.start_offer(&sessions).await {
            Ok(offer) => offer,
            Err(error) => {
                session.close().await;
                return Err(error);
            }
        };

        sessions.insert(key, session);
        select_microphone(&sessions, &microphone);
        update_channel_offers(&mut sessions, &channel).await;

        Ok(SignalingStart {
            offer,
            candidates,
            offers,
            connection_state: VoiceConnectionStatePayload {
                guild_slug: guild_slug.to_string(),
                channel_slug: channel_slug.to_string(),
                state: "connecting",
            },
        })
    }

    pub async fn apply_answer(
        &self,
        connection_id: &str,
        guild_slug: &str,
        channel_slug: &str,
        sdp: &str,
    ) -> Result<VoiceConnectionStatePayload, String> {
        if sdp.trim().is_empty() {
            return Err("voice answer SDP cannot be empty".to_string());
        }
        let key = session_key(connection_id, guild_slug, channel_slug);
        let mut sessions = self.sessions.lock().await;
        let session = sessions
            .get_mut(&key)
            .ok_or_else(|| "Voice session not found. Rejoin the voice channel.".to_string())?;
        if !session.awaiting_answer {
            return Err("No voice offer is awaiting an answer".to_string());
        }
        if !accepts_audio(sdp) {
            return Err("voice answer SDP must accept the offered audio section".to_string());
        }
        let answer = RTCSessionDescription::answer(sdp.trim().to_string())
            .map_err(|error| format!("invalid voice answer SDP: {error}"))?;
        session
            .peer_connection
            .set_remote_description(answer)
            .await
            .map_err(|error| format!("failed to apply voice answer SDP: {error}"))?;
        session.awaiting_answer = false;
        let channel = session.channel.clone();
        update_channel_offers(&mut sessions, &channel).await;
        Ok(VoiceConnectionStatePayload {
            guild_slug: guild_slug.to_string(),
            channel_slug: channel_slug.to_string(),
            state: "connecting",
        })
    }

    pub async fn apply_remote_candidate(
        &self,
        connection_id: &str,
        guild_slug: &str,
        channel_slug: &str,
        candidate: &str,
        sdp_mid: Option<&str>,
        sdp_mline_index: Option<u16>,
    ) -> Result<(), String> {
        let trimmed_candidate = candidate.trim();
        if trimmed_candidate.is_empty() {
            return Err("candidate is required".to_string());
        }
        let key = session_key(connection_id, guild_slug, channel_slug);
        let peer_connection = self
            .sessions
            .lock()
            .await
            .get(&key)
            .map(|session| Arc::clone(&session.peer_connection))
            .ok_or_else(|| "Voice session not found. Rejoin the voice channel.".to_string())?;
        let candidate = RTCIceCandidateInit {
            candidate: trimmed_candidate.to_string(),
            sdp_mid: sdp_mid.map(ToString::to_string),
            sdp_mline_index,
            ..Default::default()
        };
        peer_connection
            .add_ice_candidate(candidate)
            .await
            .map_err(|error| format!("failed to apply remote ICE candidate: {error}"))?;
        Ok(())
    }

    pub async fn leave_session(
        &self,
        connection_id: &str,
        guild_slug: &str,
        channel_slug: &str,
    ) -> Option<VoiceChannelRef> {
        let key = session_key(connection_id, guild_slug, channel_slug);
        close_session(&mut *self.sessions.lock().await, &key).await
    }

    pub async fn update_participant_state(
        &self,
        connection_id: &str,
        user_id: &str,
        guild_slug: &str,
        channel_slug: &str,
        next_state: VoiceParticipantStateUpdate,
    ) -> Result<VoiceChannelRef, String> {
        let key = session_key(connection_id, guild_slug, channel_slug);
        let mut sessions = self.sessions.lock().await;
        let session = sessions
            .get_mut(&key)
            .ok_or_else(|| "Voice session not found. Rejoin the voice channel.".to_string())?;
        if session.user_id != user_id {
            return Err("Voice session user mismatch".to_string());
        }
        session.is_muted = next_state.is_muted || next_state.is_deafened;
        session.is_deafened = next_state.is_deafened;
        session.is_speaking = next_state.is_speaking && !session.is_muted;
        let channel = session.channel.clone();
        let microphone = session.microphone.clone();
        select_microphone(&sessions, &microphone);
        Ok(channel)
    }

    pub async fn participants_for_channel(&self, channel_id: &str) -> Vec<VoiceParticipantState> {
        let mut by_user: BTreeMap<String, VoiceParticipantState> = BTreeMap::new();
        for value in self.sessions.lock().await.values() {
            if value.channel.channel_id != channel_id {
                continue;
            }
            by_user
                .entry(value.user_id.clone())
                .and_modify(|participant| {
                    participant.is_muted &= value.is_muted;
                    participant.is_deafened &= value.is_deafened;
                    participant.is_speaking |= value.is_speaking;
                })
                .or_insert_with(|| VoiceParticipantState {
                    user_id: value.user_id.clone(),
                    is_muted: value.is_muted,
                    is_deafened: value.is_deafened,
                    is_speaking: value.is_speaking,
                });
        }
        by_user.into_values().collect()
    }

    pub async fn connections_for_channel(&self, channel_id: &str) -> Vec<VoiceConnectionTarget> {
        self.sessions
            .lock()
            .await
            .iter()
            .filter(|(_, session)| session.channel.channel_id == channel_id)
            .filter_map(|(key, session)| {
                let connection_id = connection_id_from_session_key(key)?;
                Some(VoiceConnectionTarget {
                    connection_id: connection_id.to_string(),
                    user_id: session.user_id.clone(),
                    signaling: session.signaling.clone(),
                })
            })
            .collect()
    }

    pub async fn active_channel_ids_in_guild(&self, guild_id: &str) -> BTreeSet<String> {
        self.sessions
            .lock()
            .await
            .values()
            .filter(|session| session.channel.guild_id == guild_id)
            .map(|session| session.channel.channel_id.clone())
            .collect()
    }

    pub async fn channels_for_connection(&self, connection_id: &str) -> Vec<VoiceChannelRef> {
        let prefix = format!("{connection_id}:");
        let mut channels = BTreeSet::new();
        for (key, session) in self.sessions.lock().await.iter() {
            if !key.starts_with(&prefix) {
                continue;
            }
            channels.insert(session.channel.clone());
        }
        channels.into_iter().collect()
    }

    pub async fn disconnect_user_from_channel(
        &self,
        guild_id: &str,
        channel_id: &str,
        user_id: &str,
    ) -> DisconnectedVoiceSessions {
        self.disconnect_matching_sessions(guild_id, |session| {
            session.channel.channel_id == channel_id && session.user_id == user_id
        })
        .await
    }

    pub async fn disconnect_user_from_guild(
        &self,
        guild_id: &str,
        user_id: &str,
    ) -> DisconnectedVoiceSessions {
        self.disconnect_matching_sessions(guild_id, |session| session.user_id == user_id)
            .await
    }

    pub async fn disconnect_deleted_channels(
        &self,
        guild_id: &str,
        channel_id: Option<&str>,
    ) -> DisconnectedVoiceSessions {
        self.disconnect_matching_sessions(guild_id, |session| {
            channel_id.is_none_or(|id| session.channel.channel_id == id)
        })
        .await
    }

    pub async fn retain_channel_users(
        &self,
        guild_id: &str,
        channel_id: &str,
        allowed_user_ids: &HashSet<String>,
    ) -> DisconnectedVoiceSessions {
        self.disconnect_matching_sessions(guild_id, |session| {
            session.channel.channel_id == channel_id && !allowed_user_ids.contains(&session.user_id)
        })
        .await
    }

    async fn disconnect_matching_sessions(
        &self,
        guild_id: &str,
        matches: impl Fn(&VoiceSession) -> bool,
    ) -> DisconnectedVoiceSessions {
        let mut sessions = self.sessions.lock().await;
        let matching = sessions
            .iter()
            .filter_map(|(key, value)| {
                if value.channel.guild_id != guild_id || !matches(value) {
                    return None;
                }
                let connection_id = connection_id_from_session_key(key)?.to_string();
                Some((key.clone(), connection_id))
            })
            .collect::<Vec<_>>();
        let removed = matching
            .into_iter()
            .filter_map(|(key, connection_id)| Some((sessions.remove(&key)?, connection_id)))
            .collect::<Vec<_>>();
        for (session, _) in &removed {
            select_microphone(&sessions, &session.microphone);
        }

        let mut disconnected_connections = BTreeMap::<_, Vec<_>>::new();
        let mut channels = BTreeSet::new();
        for (session, connection_id) in removed {
            channels.insert(session.channel.clone());
            disconnected_connections
                .entry((
                    session.channel.channel_id.clone(),
                    session.signaling.clone(),
                ))
                .or_default()
                .push(connection_id);
            session.close().await;
        }
        for channel in channels {
            update_channel_offers(&mut sessions, &channel).await;
        }

        for connections in disconnected_connections.values_mut() {
            connections.sort_unstable();
        }
        disconnected_connections
    }

    pub async fn clear_connection(&self, connection_id: &str) {
        let prefix = format!("{connection_id}:");
        let mut sessions = self.sessions.lock().await;
        let keys = sessions
            .keys()
            .filter(|key| key.starts_with(&prefix))
            .cloned()
            .collect::<Vec<_>>();
        for key in keys {
            close_session(&mut sessions, &key).await;
        }
    }

    pub fn retry_initial_millis(&self) -> u64 {
        self.config.retry_initial_millis
    }

    pub fn retry_max_millis(&self) -> u64 {
        self.config.retry_max_millis
    }

    pub fn retry_max_attempts(&self) -> u32 {
        self.config.retry_max_attempts
    }
}

async fn close_session(sessions: &mut VoiceSessions, key: &str) -> Option<VoiceChannelRef> {
    let session = sessions.remove(key)?;
    let channel = session.channel.clone();
    select_microphone(sessions, &session.microphone);
    session.close().await;
    update_channel_offers(sessions, &channel).await;
    Some(channel)
}

fn select_microphone(sessions: &VoiceSessions, microphone: &Arc<VoiceMicrophone>) {
    microphone.select(
        sessions
            .values()
            .filter(|session| !session.is_muted && Arc::ptr_eq(&session.microphone, microphone))
            .map(|session| (session.microphone_id, session.is_speaking)),
    );
}

type ChannelMicrophones = BTreeMap<String, Arc<VoiceMicrophone>>;

fn channel_microphones(sessions: &VoiceSessions, channel: &VoiceChannelRef) -> ChannelMicrophones {
    let mut microphones = BTreeMap::new();
    for session in sessions
        .values()
        .filter(|session| &session.channel == channel)
    {
        // A user connected in several tabs still has one track per listener.
        microphones
            .entry(session.user_id.clone())
            .or_insert_with(|| session.microphone.clone());
    }
    microphones
}

async fn update_channel_offers(sessions: &mut VoiceSessions, channel: &VoiceChannelRef) {
    let microphones = channel_microphones(sessions, channel);
    for session in sessions
        .values_mut()
        .filter(|session| &session.channel == channel)
    {
        // Changes while an offer is outstanding are picked up after its answer.
        if session.awaiting_answer {
            continue;
        }
        let result = async {
            if session.sync_tracks(&microphones).await? {
                let offer = session.create_offer().await?;
                let _ = session.offers.send(offer);
            }
            Ok::<_, String>(())
        }
        .await;
        if let Err(error) = result {
            tracing::warn!(user_id = %session.user_id, %error, "Failed to update voice tracks");
        }
    }
}

impl VoiceSession {
    async fn start_offer(&mut self, sessions: &VoiceSessions) -> Result<VoiceOfferPayload, String> {
        self.peer_connection
            .add_transceiver_from_kind(RtpCodecKind::Audio, None)
            .await
            .map_err(|error| format!("failed to configure microphone transceiver: {error}"))?;
        self.sync_tracks(&channel_microphones(sessions, &self.channel))
            .await?;
        self.create_offer().await
    }

    async fn create_offer(&mut self) -> Result<VoiceOfferPayload, String> {
        let offer = self
            .peer_connection
            .create_offer(None)
            .await
            .map_err(|error| format!("failed to create voice offer: {error}"))?;
        // Chromium requires the final CRLF.
        let sdp = offer.sdp.clone();
        self.peer_connection
            .set_local_description(offer)
            .await
            .map_err(|error| format!("failed to set voice local description: {error}"))?;
        self.awaiting_answer = true;
        Ok(VoiceOfferPayload {
            guild_slug: self.signaling.guild_slug.clone(),
            channel_slug: self.signaling.channel_slug.clone(),
            sdp,
            sdp_type: "offer",
        })
    }

    async fn sync_tracks(&mut self, microphones: &ChannelMicrophones) -> Result<bool, String> {
        let departing = self
            .outgoing
            .iter()
            .filter(|(user_id, track)| {
                !microphones.get(*user_id).is_some_and(|microphone| {
                    track
                        .source
                        .upgrade()
                        .is_some_and(|source| Arc::ptr_eq(&source, microphone))
                })
            })
            .map(|(user_id, _)| user_id.clone())
            .collect::<Vec<_>>();
        let mut changed = !departing.is_empty();
        for user_id in departing {
            let track = &self.outgoing[&user_id];
            track
                .transceiver
                .stop()
                .await
                .map_err(|error| format!("failed to stop voice track: {error}"))?;
            self.outgoing.remove(&user_id);
        }
        for (user_id, source) in microphones {
            if user_id == &self.user_id || self.outgoing.contains_key(user_id) {
                continue;
            }
            let ssrc = rand::random();
            let track = opus_track(user_id, ssrc);
            let transceiver = self
                .peer_connection
                .add_transceiver_from_track(
                    track.clone(),
                    Some(RTCRtpTransceiverInit {
                        direction: RTCRtpTransceiverDirection::Sendonly,
                        streams: vec![user_id.clone()],
                        send_encodings: Vec::new(),
                    }),
                )
                .await
                .map_err(|error| format!("failed to add voice track: {error}"))?;
            let relay = tokio::spawn(relay_audio(source.subscribe(), track, ssrc));
            self.outgoing.insert(
                user_id.clone(),
                ForwardedTrack {
                    source: Arc::downgrade(source),
                    transceiver,
                    relay,
                },
            );
            changed = true;
        }
        Ok(changed)
    }

    async fn close(mut self) {
        drop(self.offers);
        self.outgoing.clear();
        // Only close stops the peer's driver task and sockets.
        if let Err(error) = self.peer_connection.close().await {
            tracing::debug!(user_id = %self.user_id, %error, "Failed to close voice peer connection");
        }
    }
}

async fn relay_audio(
    mut packets: broadcast::Receiver<Packet>,
    track: Arc<TrackLocalStaticRTP>,
    ssrc: u32,
) {
    loop {
        match packets.recv().await {
            Ok(mut packet) => {
                packet.header.ssrc = ssrc;
                packet.header.payload_type = OPUS_PAYLOAD_TYPE;
                if let Err(error) = track.write_rtp(packet).await {
                    tracing::debug!(%error, "Voice audio relay ended");
                    break;
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
}

fn opus_codec() -> RTCRtpCodec {
    RTCRtpCodec {
        mime_type: MIME_TYPE_OPUS.into(),
        clock_rate: OPUS_CLOCK_RATE,
        channels: 2,
        sdp_fmtp_line: "minptime=10;useinbandfec=1".into(),
        ..Default::default()
    }
}

fn opus_track(user_id: &str, ssrc: u32) -> Arc<TrackLocalStaticRTP> {
    Arc::new(TrackLocalStaticRTP::new(MediaStreamTrack::new(
        user_id.to_string(),
        format!("voice-{ssrc}"),
        user_id.to_string(),
        RtpCodecKind::Audio,
        vec![RTCRtpEncodingParameters {
            rtp_coding_parameters: RTCRtpCodingParameters {
                ssrc: Some(ssrc),
                ..Default::default()
            },
            codec: opus_codec(),
            ..Default::default()
        }],
    )))
}

async fn create_peer_connection(
    ice_servers: Vec<RTCIceServer>,
    handler: VoiceEventHandler,
) -> Result<Arc<dyn PeerConnection>, String> {
    let mut media_engine = MediaEngine::default();
    // Both legs of the relay use Opus so forwarding needs no transcoding.
    media_engine
        .register_codec(
            RTCRtpCodecParameters {
                rtp_codec: opus_codec(),
                payload_type: OPUS_PAYLOAD_TYPE,
            },
            RtpCodecKind::Audio,
        )
        .map_err(|error| format!("failed to register Opus: {error}"))?;
    let interceptor_registry = register_default_interceptors(Registry::new(), &mut media_engine)
        .map_err(|error| format!("failed to register voice interceptors: {error}"))?;
    let peer_connection = PeerConnectionBuilder::new()
        .with_configuration(
            RTCConfigurationBuilder::new()
                .with_ice_servers(ice_servers)
                .with_bundle_policy(RTCBundlePolicy::MaxBundle)
                .build(),
        )
        .with_media_engine(media_engine)
        .with_interceptor_registry(interceptor_registry)
        .with_handler(Arc::new(handler))
        // webrtc 0.17 gathered on every interface by itself; 0.21 binds only
        // what it is given. The wildcard expands to one socket per usable IPv4
        // interface. `[::]:0` stays out: on a host with no usable IPv6 address
        // (Docker's default bridge) it is bound verbatim, which either logs a
        // bind error on every join or advertises `::` as a host candidate.
        .with_udp_addrs(vec!["0.0.0.0:0"])
        .build()
        .await
        .map_err(|error| format!("failed to create voice peer connection: {error}"))?;
    Ok(Arc::new(peer_connection))
}

/// Whether an answer takes up the audio section every voice offer contains.
/// A section is declined by answering it with port 0 (RFC 3264 section 6).
///
/// Checked here because webrtc 0.21.5 applies an answer without any media
/// section as if it were valid, leaving a session that can never connect.
fn accepts_audio(sdp: &str) -> bool {
    sdp.lines()
        .filter_map(|line| line.trim().strip_prefix("m=audio "))
        .filter_map(|media| media.split_whitespace().next())
        .any(|port| port != "0")
}

fn session_key(connection_id: &str, guild_slug: &str, channel_slug: &str) -> String {
    format!("{connection_id}:{guild_slug}:{channel_slug}")
}

fn connection_id_from_session_key(session_key: &str) -> Option<&str> {
    session_key
        .split(':')
        .next()
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rtc::rtp::header::Header;
    use tokio::{net::UdpSocket, sync::Notify, time::timeout};
    use webrtc::peer_connection::RTCPeerConnectionState;

    use super::*;

    /// Tests must not depend on a public STUN server: without one, only host
    /// candidates are gathered, which suffice on one machine.
    fn runtime_without_stun() -> VoiceRuntime {
        VoiceRuntime::new(VoiceConfig {
            stun_urls: Vec::new(),
            ..VoiceConfig::default()
        })
    }

    /// A runtime whose STUN server is the returned socket, which stays silent
    /// unless the test answers.
    async fn runtime_with_local_stun() -> (VoiceRuntime, UdpSocket) {
        let stun_server = UdpSocket::bind("127.0.0.1:0")
            .await
            .expect("STUN socket should bind");
        let stun_addr = stun_server
            .local_addr()
            .expect("STUN socket should have an address");
        let runtime = VoiceRuntime::new(VoiceConfig {
            stun_urls: vec![format!("stun:{stun_addr}")],
            ..VoiceConfig::default()
        });
        (runtime, stun_server)
    }

    /// A STUN Binding success response (RFC 8489) reporting `203.0.113.7:40000`.
    fn stun_binding_response(request: &[u8]) -> Vec<u8> {
        const MAGIC_COOKIE: [u8; 4] = [0x21, 0x12, 0xa4, 0x42];
        let mut response = vec![0x01, 0x01, 0x00, 12];
        // The magic cookie and transaction ID are echoed from the request.
        response.extend_from_slice(&request[4..20]);
        // XOR-MAPPED-ADDRESS, 8 bytes, IPv4.
        response.extend_from_slice(&[0x00, 0x20, 0x00, 8, 0x00, 0x01]);
        let port = 40_000_u16.to_be_bytes();
        response.extend(port.iter().zip(MAGIC_COOKIE).map(|(byte, key)| byte ^ key));
        let address = [203_u8, 0, 113, 7];
        response.extend(
            address
                .iter()
                .zip(MAGIC_COOKIE)
                .map(|(byte, key)| byte ^ key),
        );
        response
    }

    /// Plays the browser: forwards its gathered candidates for trickling and
    /// reports when the connection comes up.
    struct BrowserPeerHandler {
        candidates: mpsc::UnboundedSender<RTCIceCandidateInit>,
        connected: Arc<Notify>,
        tracks: mpsc::UnboundedSender<Arc<dyn TrackRemote>>,
    }

    #[async_trait::async_trait]
    impl PeerConnectionEventHandler for BrowserPeerHandler {
        async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
            if let Ok(candidate) = event.candidate.to_json() {
                let _ = self.candidates.send(candidate);
            }
        }

        async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
            if state == RTCPeerConnectionState::Connected {
                self.connected.notify_one();
            }
        }

        async fn on_track(&self, track: Arc<dyn TrackRemote>) {
            let _ = self.tracks.send(track);
        }
    }

    struct BrowserPeer {
        connection_id: &'static str,
        user_id: &'static str,
        connection: Arc<dyn PeerConnection>,
        microphone: Arc<TrackLocalStaticRTP>,
        ssrc: u32,
        tracks: mpsc::UnboundedReceiver<Arc<dyn TrackRemote>>,
        signaling: JoinHandle<()>,
    }

    impl BrowserPeer {
        async fn connect(
            runtime: Arc<VoiceRuntime>,
            connection_id: &'static str,
            user_id: &'static str,
        ) -> Self {
            let start = runtime
                .start_signaling(
                    connection_id,
                    user_id,
                    "guild",
                    "voice-room",
                    "guild-id",
                    "room-id",
                )
                .await
                .expect("voice signaling should start");
            let (candidate_tx, mut candidate_rx) = mpsc::unbounded_channel();
            let (track_tx, tracks) = mpsc::unbounded_channel();
            let connected = Arc::new(Notify::new());
            let mut media_engine = MediaEngine::default();
            media_engine.register_default_codecs().unwrap();
            let connection: Arc<dyn PeerConnection> = Arc::new(
                PeerConnectionBuilder::new()
                    .with_media_engine(media_engine)
                    .with_handler(Arc::new(BrowserPeerHandler {
                        candidates: candidate_tx,
                        connected: Arc::clone(&connected),
                        tracks: track_tx,
                    }))
                    .with_udp_addrs(vec!["0.0.0.0:0"])
                    .build()
                    .await
                    .unwrap(),
            );
            let ssrc = rand::random();
            let microphone = opus_track(user_id, ssrc);
            connection.add_track(microphone.clone()).await.unwrap();

            let SignalingStart {
                offer,
                mut candidates,
                mut offers,
                ..
            } = start;
            let signaling_connection = connection.clone();
            let signaling = tokio::spawn(async move {
                // Answer before gathering finishes. Both peers learn the other's
                // candidates through trickle and answer subsequent roster offers.
                let answer_offer = async |offer: VoiceOfferPayload| {
                    signaling_connection
                        .set_remote_description(RTCSessionDescription::offer(offer.sdp).unwrap())
                        .await
                        .unwrap();
                    let answer = signaling_connection.create_answer(None).await.unwrap();
                    let sdp = answer.sdp.clone();
                    signaling_connection
                        .set_local_description(answer)
                        .await
                        .unwrap();
                    runtime
                        .apply_answer(connection_id, "guild", "voice-room", &sdp)
                        .await
                        .unwrap();
                };
                answer_offer(offer).await;
                loop {
                    tokio::select! {
                        Some(offer) = offers.recv() => answer_offer(offer).await,
                        Some(candidate) = candidate_rx.recv() => {
                            runtime.apply_remote_candidate(connection_id, "guild", "voice-room", &candidate.candidate, Some("0"), Some(0)).await.unwrap();
                        }
                        Some(candidate) = candidates.recv() => {
                            signaling_connection.add_ice_candidate(RTCIceCandidateInit {
                                candidate: candidate.candidate,
                                sdp_mid: candidate.sdp_mid,
                                sdp_mline_index: candidate.sdp_mline_index,
                                ..Default::default()
                            }).await.unwrap();
                        }
                        else => break,
                    }
                }
            });
            timeout(Duration::from_secs(10), connected.notified())
                .await
                .expect("browser should connect to the server peer");
            Self {
                connection_id,
                user_id,
                connection,
                microphone,
                ssrc,
                tracks,
                signaling,
            }
        }

        async fn close(self, runtime: &VoiceRuntime) {
            self.signaling.abort();
            self.connection.close().await.unwrap();
            runtime
                .leave_session(self.connection_id, "guild", "voice-room")
                .await;
        }

        async fn set_microphone_state(&self, runtime: &VoiceRuntime, muted: bool, speaking: bool) {
            runtime
                .update_participant_state(
                    self.connection_id,
                    self.user_id,
                    "guild",
                    "voice-room",
                    VoiceParticipantStateUpdate {
                        is_muted: muted,
                        is_deafened: false,
                        is_speaking: speaking,
                    },
                )
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn answer_and_trickled_candidates_complete_the_handshake() {
        // The STUN server never answers, so gathering is still under way when
        // the peers connect.
        let (runtime, _stun_server) = runtime_with_local_stun().await;
        let runtime = Arc::new(runtime);
        let browser = BrowserPeer::connect(runtime.clone(), "conn-1", "user-1").await;
        browser.close(&runtime).await;
    }

    const OPUS_SILENCE: [u8; 3] = [0xf8, 0xff, 0xfe];

    async fn while_sending_audio<T>(
        speaker: &BrowserPeer,
        first_sequence: u16,
        payload: [u8; 3],
        receive: impl Future<Output = T>,
    ) -> T {
        let send_audio = async {
            let mut interval = tokio::time::interval(Duration::from_millis(20));
            for sequence_number in first_sequence.. {
                interval.tick().await;
                speaker
                    .microphone
                    .write_rtp(Packet {
                        header: Header {
                            version: 2,
                            payload_type: OPUS_PAYLOAD_TYPE,
                            sequence_number,
                            timestamp: u32::from(sequence_number) * 960,
                            ssrc: speaker.ssrc,
                            ..Default::default()
                        },
                        payload: payload.to_vec().into(),
                    })
                    .await
                    .unwrap();
            }
        };
        timeout(Duration::from_secs(10), async {
            tokio::select! {
                () = send_audio => panic!("microphone stopped before forwarding audio"),
                result = receive => result,
            }
        })
        .await
        .expect("listener should receive relayed RTP")
    }

    async fn receive_audio(track: &dyn TrackRemote, payload: [u8; 3]) -> Packet {
        while let Some(event) = track.poll().await {
            if let TrackRemoteEvent::OnRtpPacket(packet) = event
                && packet.payload[..] == payload
            {
                return packet;
            }
        }
        panic!("remote track ended before receiving audio");
    }

    async fn assert_audio_arrives(
        speaker: &BrowserPeer,
        listener: &mut BrowserPeer,
    ) -> Arc<dyn TrackRemote> {
        while_sending_audio(speaker, 1, OPUS_SILENCE, async {
            let track = listener
                .tracks
                .recv()
                .await
                .expect("remote track should open");
            assert_eq!(track.stream_id().await, speaker.user_id);
            receive_audio(track.as_ref(), OPUS_SILENCE).await;
            track
        })
        .await
    }

    #[tokio::test]
    async fn forwards_audio_in_both_directions_after_a_participant_joins() {
        let runtime = Arc::new(runtime_without_stun());
        let mut alice = BrowserPeer::connect(runtime.clone(), "conn-1", "alice").await;
        let mut bob = BrowserPeer::connect(runtime.clone(), "conn-2", "bob").await;
        assert_audio_arrives(&alice, &mut bob).await;
        assert_audio_arrives(&bob, &mut alice).await;
        bob.close(&runtime).await;
        alice.close(&runtime).await;
    }

    #[tokio::test]
    async fn switches_same_users_microphone_on_the_existing_outgoing_track() {
        let runtime = Arc::new(runtime_without_stun());
        let first = BrowserPeer::connect(runtime.clone(), "conn-1", "alice").await;
        let mut listener = BrowserPeer::connect(runtime.clone(), "conn-2", "bob").await;
        let second = BrowserPeer::connect(runtime.clone(), "conn-3", "alice").await;
        let track = assert_audio_arrives(&first, &mut listener).await;

        first.set_microphone_state(&runtime, true, false).await;
        let second_payload = [0xf8, 0xff, 0xfd];
        let switched = while_sending_audio(
            &second,
            30_000,
            second_payload,
            receive_audio(track.as_ref(), second_payload),
        )
        .await;
        assert!(switched.header.sequence_number < 30_000);

        first.set_microphone_state(&runtime, false, true).await;
        let first_payload = [0xf8, 0xff, 0xfc];
        while_sending_audio(
            &first,
            100,
            first_payload,
            receive_audio(track.as_ref(), first_payload),
        )
        .await;

        first.close(&runtime).await;
        let fallback_payload = [0xf8, 0xff, 0xfb];
        while_sending_audio(
            &second,
            30_100,
            fallback_payload,
            receive_audio(track.as_ref(), fallback_payload),
        )
        .await;
        assert!(listener.tracks.try_recv().is_err());

        second.close(&runtime).await;
        listener.close(&runtime).await;
    }

    #[tokio::test]
    async fn start_signaling_returns_offer_and_connecting_state() {
        let runtime = runtime_without_stun();
        let mut start = runtime
            .start_signaling(
                "conn-1",
                "user-1",
                "guild",
                "voice-room",
                "guild-id",
                "voice-room-id",
            )
            .await
            .expect("voice signaling should start");
        assert_eq!(start.offer.sdp_type, "offer");
        assert!(
            start.offer.sdp.ends_with("\r\n"),
            "Chromium needs the last SDP line to be terminated"
        );
        assert_eq!(start.connection_state.state, "connecting");
        timeout(Duration::from_secs(1), start.candidates.recv())
            .await
            .expect("a candidate should follow the offer")
            .expect("voice signaling should emit at least one ICE candidate");
    }

    #[tokio::test]
    async fn candidates_are_sent_as_soon_as_they_are_gathered() {
        let (runtime, stun_server) = runtime_with_local_stun().await;
        // The client gives up on a join after two seconds.
        let mut start = timeout(
            Duration::from_secs(1),
            runtime.start_signaling(
                "conn-1",
                "user-1",
                "guild",
                "voice-room",
                "guild-id",
                "voice-room-id",
            ),
        )
        .await
        .expect("the offer should not wait for the STUN server")
        .expect("voice signaling should start");

        let host = timeout(Duration::from_secs(1), start.candidates.recv())
            .await
            .expect("host candidates should not wait for the STUN server")
            .expect("candidates should not end before the session");
        assert!(
            host.candidate.contains("typ host"),
            "expected a host candidate, got {}",
            host.candidate
        );
        assert_eq!(host.guild_slug, "guild");
        assert_eq!(host.channel_slug, "voice-room");

        // Answer a single request: other local addresses stay without one.
        let mut request = [0_u8; 1_500];
        let (_, local_addr) = timeout(Duration::from_secs(1), stun_server.recv_from(&mut request))
            .await
            .expect("gathering should ask the STUN server")
            .expect("STUN request should be readable");
        stun_server
            .send_to(&stun_binding_response(&request), local_addr)
            .await
            .expect("STUN response should be sent");
        let server_reflexive = async {
            loop {
                let candidate = start
                    .candidates
                    .recv()
                    .await
                    .expect("candidates should not end before the session");
                if candidate.candidate.contains("typ srflx") {
                    return candidate.candidate;
                }
            }
        };
        let server_reflexive = timeout(Duration::from_secs(1), server_reflexive)
            .await
            .expect("the server-reflexive candidate should follow its STUN answer");
        assert!(
            server_reflexive.contains("203.0.113.7 40000"),
            "expected the address the STUN server reported, got {server_reflexive}"
        );
    }

    #[tokio::test]
    async fn candidates_end_when_the_session_closes() {
        let (runtime, _stun_server) = runtime_with_local_stun().await;
        let mut start = runtime
            .start_signaling(
                "conn-1",
                "user-1",
                "guild",
                "voice-room",
                "guild-id",
                "voice-room-id",
            )
            .await
            .expect("voice signaling should start");
        runtime.leave_session("conn-1", "guild", "voice-room").await;
        timeout(Duration::from_secs(1), async {
            while start.candidates.recv().await.is_some() {}
        })
        .await
        .expect("candidates should end with the session");
    }

    #[tokio::test]
    async fn apply_answer_requires_existing_session() {
        let runtime = runtime_without_stun();
        let err = runtime
            .apply_answer("conn-1", "guild", "voice-room", "v=0")
            .await
            .expect_err("answer should fail without voice session");
        assert!(err.contains("Voice session not found"));
    }

    #[tokio::test]
    async fn leave_session_is_idempotent() {
        let runtime = runtime_without_stun();
        runtime.leave_session("conn-1", "guild", "voice-room").await;
        runtime.leave_session("conn-1", "guild", "voice-room").await;
        assert!(runtime.sessions.lock().await.is_empty());
    }

    #[tokio::test]
    async fn start_signaling_switches_connection_to_latest_channel_within_guild() {
        let runtime = runtime_without_stun();
        runtime
            .start_signaling(
                "conn-1",
                "user-1",
                "guild",
                "voice-a",
                "guild-id",
                "voice-a-id",
            )
            .await
            .expect("initial signaling should start");
        runtime
            .start_signaling(
                "conn-1",
                "user-1",
                "renamed-guild",
                "voice-b",
                "guild-id",
                "voice-b-id",
            )
            .await
            .expect("switch signaling should start");

        assert!(
            runtime
                .participants_for_channel("voice-a-id")
                .await
                .is_empty()
        );
        let participants = runtime.participants_for_channel("voice-b-id").await;
        assert_eq!(participants.len(), 1);
        assert_eq!(participants[0].user_id, "user-1");
        assert_eq!(
            runtime.channels_for_connection("conn-1").await,
            vec![VoiceChannelRef {
                guild_id: "guild-id".to_string(),
                channel_id: "voice-b-id".to_string(),
            }]
        );
    }

    #[tokio::test]
    async fn participant_state_updates_clear_speaking_when_muted() {
        let runtime = runtime_without_stun();
        runtime
            .start_signaling(
                "conn-1",
                "user-1",
                "guild",
                "voice-room",
                "guild-id",
                "voice-room-id",
            )
            .await
            .expect("voice signaling should start");
        runtime
            .update_participant_state(
                "conn-1",
                "user-1",
                "guild",
                "voice-room",
                VoiceParticipantStateUpdate {
                    is_muted: true,
                    is_deafened: true,
                    is_speaking: true,
                },
            )
            .await
            .expect("voice participant state update should work");
        let participants = runtime.participants_for_channel("voice-room-id").await;
        assert_eq!(participants.len(), 1);
        assert_eq!(participants[0].user_id, "user-1");
        assert!(participants[0].is_muted);
        assert!(participants[0].is_deafened);
        assert!(!participants[0].is_speaking);
    }

    fn signaling_context(guild_slug: &str, channel_slug: &str) -> VoiceSignalingContext {
        VoiceSignalingContext {
            guild_slug: guild_slug.to_string(),
            channel_slug: channel_slug.to_string(),
        }
    }

    #[tokio::test]
    async fn disconnect_user_from_channel_removes_only_target_sessions() {
        let runtime = runtime_without_stun();
        runtime
            .start_signaling(
                "conn-1",
                "user-1",
                "guild",
                "voice-a",
                "guild-id",
                "voice-a-id",
            )
            .await
            .expect("first user session should start");
        runtime
            .start_signaling(
                "conn-2",
                "user-1",
                "guild",
                "renamed-voice-a",
                "guild-id",
                "voice-a-id",
            )
            .await
            .expect("second user session should start");
        runtime
            .start_signaling(
                "conn-3",
                "user-2",
                "guild",
                "voice-a",
                "guild-id",
                "voice-a-id",
            )
            .await
            .expect("other user session should start");
        runtime
            .start_signaling(
                "conn-4",
                "user-1",
                "guild",
                "voice-b",
                "guild-id",
                "voice-b-id",
            )
            .await
            .expect("other channel session should start");

        let disconnected = runtime
            .disconnect_user_from_channel("guild-id", "voice-a-id", "user-1")
            .await;
        assert_eq!(
            disconnected,
            BTreeMap::from([
                (
                    ("voice-a-id".into(), signaling_context("guild", "voice-a")),
                    vec!["conn-1".into()]
                ),
                (
                    (
                        "voice-a-id".into(),
                        signaling_context("guild", "renamed-voice-a")
                    ),
                    vec!["conn-2".into()]
                ),
            ])
        );

        let channel_a_participants = runtime.participants_for_channel("voice-a-id").await;
        assert_eq!(channel_a_participants.len(), 1);
        assert_eq!(channel_a_participants[0].user_id, "user-2");

        let channel_b_participants = runtime.participants_for_channel("voice-b-id").await;
        assert_eq!(channel_b_participants.len(), 1);
        assert_eq!(channel_b_participants[0].user_id, "user-1");

        let repeated_disconnect = runtime
            .disconnect_user_from_channel("guild-id", "voice-a-id", "user-1")
            .await;
        assert!(repeated_disconnect.is_empty());
    }

    #[tokio::test]
    async fn disconnect_user_from_guild_removes_only_that_users_sessions_in_the_guild() {
        let runtime = runtime_without_stun();
        for (connection, user, guild, channel, guild_id, channel_id) in [
            (
                "conn-1",
                "target",
                "guild",
                "voice-a",
                "guild-id",
                "voice-a-id",
            ),
            (
                "conn-2",
                "target",
                "renamed-guild",
                "voice-b",
                "guild-id",
                "voice-b-id",
            ),
            (
                "conn-3",
                "target",
                "guild",
                "voice-a",
                "guild-id",
                "voice-a-id",
            ),
            (
                "conn-1",
                "target",
                "other-guild",
                "voice-a",
                "other-guild-id",
                "other-voice-a-id",
            ),
            (
                "conn-4",
                "other-user",
                "guild",
                "voice-a",
                "guild-id",
                "voice-a-id",
            ),
        ] {
            runtime
                .start_signaling(connection, user, guild, channel, guild_id, channel_id)
                .await
                .expect("voice signaling should start");
        }

        assert_eq!(
            runtime
                .disconnect_user_from_guild("guild-id", "target")
                .await,
            BTreeMap::from([
                (
                    ("voice-a-id".into(), signaling_context("guild", "voice-a")),
                    vec!["conn-1".into(), "conn-3".into()]
                ),
                (
                    (
                        "voice-b-id".into(),
                        signaling_context("renamed-guild", "voice-b")
                    ),
                    vec!["conn-2".into()]
                ),
            ])
        );
        assert_eq!(
            runtime.participants_for_channel("voice-a-id").await[0].user_id,
            "other-user"
        );
        assert!(
            runtime
                .participants_for_channel("voice-b-id")
                .await
                .is_empty()
        );
        assert_eq!(
            runtime.participants_for_channel("other-voice-a-id").await[0].user_id,
            "target"
        );
        assert!(
            runtime
                .disconnect_user_from_guild("guild-id", "target")
                .await
                .is_empty()
        );
    }

    #[tokio::test]
    async fn answers_that_do_not_accept_audio_are_rejected() {
        let runtime = runtime_without_stun();
        runtime
            .start_signaling(
                "conn-1",
                "user-1",
                "guild",
                "voice-room",
                "guild-id",
                "voice-room-id",
            )
            .await
            .expect("voice signaling should start");

        let session = "v=0\r\no=- 0 2 IN IP4 127.0.0.1\r\ns=Discool Answer\r\nt=0 0\r\n";
        let declined = format!("{session}m=audio 0 UDP/TLS/RTP/SAVPF 111\r\n");
        for sdp in [session, declined.as_str()] {
            let result = runtime
                .apply_answer("conn-1", "guild", "voice-room", sdp)
                .await;
            assert!(result.is_err(), "answer was accepted: {sdp:?}");
        }
    }
}
