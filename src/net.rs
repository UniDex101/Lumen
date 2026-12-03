//! Tier 3 Multiplayer Networking (`Lumen.net.*`) backed by Sunrise's `PayloadsRegistrar`.
//!
//! Registers one multiplexed bidirectional custom-payload channel `lumen:script_msg`
//! (`PayloadProtocol::Play`, `PayloadDirection::Bidirectional`, `optional = true`,
//! `HandlerThread::Main`) so Lua and TypeScript mods can freely send typed JSON packets
//! between server and client on arbitrary named sub-channels without touching Rust.

use std::sync::{Arc, LazyLock, Mutex};

use mod_api::{
    ClientHost, HandlerThread, IPayloadContext, IPayloadHandler, PayloadBytes, PayloadDeclaration,
    PayloadDirection, PayloadHandleError, PayloadId, PayloadProtocol, Registrar, ServerHost,
};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;

pub const LUMEN_CHANNEL_ID: &str = "lumen:script_msg";
const MAX_PACKET_BYTES: usize = 256 * 1024;
const MAX_QUEUE_LEN: usize = 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScriptPacketEnvelope {
    pub mod_id: String,
    pub channel: String,
    pub payload: JsonValue,
}

#[derive(Debug, Clone)]
pub struct InboundServerPacket {
    pub player: String,
    pub envelope: ScriptPacketEnvelope,
}

#[derive(Debug, Clone)]
pub struct InboundClientPacket {
    pub envelope: ScriptPacketEnvelope,
}

static OUTBOUND_C2S: LazyLock<Mutex<Vec<ScriptPacketEnvelope>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));
static INBOUND_C2S: LazyLock<Mutex<Vec<InboundServerPacket>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));
static INBOUND_S2C: LazyLock<Mutex<Vec<InboundClientPacket>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

pub fn encode_envelope(env: &ScriptPacketEnvelope) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec(env).map_err(|e| format!("encode packet: {}", e))?;
    if bytes.len() > MAX_PACKET_BYTES {
        return Err(format!(
            "packet on '{}' exceeds {} byte limit ({} bytes)",
            env.channel,
            MAX_PACKET_BYTES,
            bytes.len()
        ));
    }
    Ok(bytes)
}

pub fn decode_envelope(bytes: &[u8]) -> Result<ScriptPacketEnvelope, String> {
    if bytes.len() > MAX_PACKET_BYTES {
        return Err("packet exceeds 256 KiB limit".into());
    }
    serde_json::from_slice(bytes).map_err(|e| format!("invalid lumen:script_msg json: {}", e))
}

struct ServerPayloadHandler;

impl IPayloadHandler for ServerPayloadHandler {
    fn handle(
        &self,
        payload: PayloadBytes,
        context: &mut dyn IPayloadContext,
    ) -> Result<(), PayloadHandleError> {
        let env = decode_envelope(&payload.0).map_err(PayloadHandleError::Failed)?;
        let player_name = match (context.player(), context.server_host()) {
            (Ok(p), Ok(host)) => p
                .name(host)
                .map(str::to_string)
                .unwrap_or_else(|| format!("{:032x}", p.uuid())),
            (Ok(p), Err(_)) => format!("{:032x}", p.uuid()),
            _ => String::new(),
        };
        if let Ok(mut q) = INBOUND_C2S.lock() {
            if q.len() < MAX_QUEUE_LEN {
                q.push(InboundServerPacket {
                    player: player_name,
                    envelope: env,
                });
            }
        }
        Ok(())
    }
}

struct ClientPayloadHandler;

impl IPayloadHandler for ClientPayloadHandler {
    fn handle(
        &self,
        payload: PayloadBytes,
        _context: &mut dyn IPayloadContext,
    ) -> Result<(), PayloadHandleError> {
        let env = decode_envelope(&payload.0).map_err(PayloadHandleError::Failed)?;
        if let Ok(mut q) = INBOUND_S2C.lock() {
            if q.len() < MAX_QUEUE_LEN {
                q.push(InboundClientPacket { envelope: env });
            }
        }
        Ok(())
    }
}

/// Register the `lumen:script_msg` bidirectional Play payload channel with Sunrise.
pub fn register_payloads(reg: &mut dyn Registrar) {
    let decl = PayloadDeclaration::new(
        PayloadId(LUMEN_CHANNEL_ID.to_string()),
        "1".to_string(),
        PayloadProtocol::Play,
        PayloadDirection::Bidirectional,
        true,
        HandlerThread::Main,
        mod_api::PayloadDelivery::Reliable,
    );
    reg.add_payload(
        decl,
        Some(Arc::new(ServerPayloadHandler)),
        Some(Arc::new(ClientPayloadHandler)),
    );
}

/// Send a packet from server to a single player (`Some(name)`) or all online players (`None`).
/// Returns the number of players the payload was queued for.
pub fn send_to_client(
    host: &mut dyn ServerHost,
    player_name: Option<&str>,
    mod_id: &str,
    channel: &str,
    payload: JsonValue,
) -> Result<u32, String> {
    let env = ScriptPacketEnvelope {
        mod_id: mod_id.to_string(),
        channel: channel.to_string(),
        payload,
    };
    let bytes = encode_envelope(&env)?;
    let id = PayloadId(LUMEN_CHANNEL_ID.to_string());

    if let Some(name) = player_name {
        let Some(p) = host.players().player_by_name(name) else {
            return Ok(0);
        };
        match p.send_payload(host, &id, PayloadBytes(bytes)) {
            Ok(_) => Ok(1),
            Err(_) => Ok(0),
        }
    } else {
        let players = host.players().server_players();
        if players.is_empty() {
            return Ok(0);
        }
        Ok(host.players_send_payload(&players, &id, PayloadBytes(bytes)))
    }
}

/// Queue a client-to-server packet to be transmitted on the next `client_tick_post`.
pub fn queue_send_to_server(mod_id: &str, channel: &str, payload: JsonValue) -> Result<(), String> {
    let env = ScriptPacketEnvelope {
        mod_id: mod_id.to_string(),
        channel: channel.to_string(),
        payload,
    };
    // Validate size immediately so callers get prompt errors.
    let _ = encode_envelope(&env)?;
    if let Ok(mut q) = OUTBOUND_C2S.lock() {
        if q.len() >= MAX_QUEUE_LEN {
            return Err("client->server outbound packet queue is full".into());
        }
        q.push(env);
    }
    Ok(())
}

/// Flush queued client-to-server packets via `ClientHost::send_payload_to_server`.
pub fn pump_client_outbound(host: &mut dyn ClientHost) {
    let pending: Vec<ScriptPacketEnvelope> = OUTBOUND_C2S
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default();
    if pending.is_empty() {
        return;
    }
    let id = PayloadId(LUMEN_CHANNEL_ID.to_string());
    for env in pending {
        if let Ok(bytes) = encode_envelope(&env) {
            let _ = host.send_payload_to_server(&id, PayloadBytes(bytes));
        }
    }
}

pub fn drain_inbound_server() -> Vec<InboundServerPacket> {
    INBOUND_C2S
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

pub fn drain_inbound_client() -> Vec<InboundClientPacket> {
    INBOUND_S2C
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

/// Helper for tests or local loopback simulation.
#[cfg(test)]
#[allow(dead_code)]
pub fn inject_inbound_for_test(player: Option<&str>, env: ScriptPacketEnvelope) {
    if let Some(p) = player {
        if let Ok(mut q) = INBOUND_C2S.lock() {
            q.push(InboundServerPacket {
                player: p.to_string(),
                envelope: env,
            });
        }
    } else if let Ok(mut q) = INBOUND_S2C.lock() {
        q.push(InboundClientPacket { envelope: env });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn envelope_roundtrips_and_enforces_size_limit() {
        let env = ScriptPacketEnvelope {
            mod_id: "broken_script".into(),
            channel: "jumpscare".into(),
            payload: json!({ "intensity": 0.9, "message": "BEHIND YOU" }),
        };
        let bytes = encode_envelope(&env).unwrap();
        let decoded = decode_envelope(&bytes).unwrap();
        assert_eq!(decoded, env);

        let huge = ScriptPacketEnvelope {
            mod_id: "x".into(),
            channel: "spam".into(),
            payload: json!("a".repeat(MAX_PACKET_BYTES + 100)),
        };
        assert!(encode_envelope(&huge).is_err());
    }
}
