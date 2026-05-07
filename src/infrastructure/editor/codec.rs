use bytes::{Buf, BufMut, BytesMut};
use std::io;
use tokio_util::codec::{Decoder, Encoder};

use crate::domain::editor::{AgentCommand, AgentResponse, EditorEvent};

/// MessagePack codec with 4-byte big-endian length prefix framing.
pub struct MessagePackCodec;

impl Decoder for MessagePackCodec {
    type Item = EditorEvent;
    type Error = io::Error;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        if src.len() < 4 {
            return Ok(None);
        }

        let len = {
            let mut buf = &src[..4];
            buf.get_u32() as usize
        };

        if src.len() < 4 + len {
            return Ok(None);
        }

        src.advance(4);
        let payload = src.split_to(len);

        match rmp_serde::from_slice(&payload) {
            Ok(event) => Ok(Some(event)),
            Err(e) => {
                tracing::error!("MessagePack decode error: {}", e);
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("msgpack decode error: {}", e),
                ))
            }
        }
    }
}

impl Encoder<AgentCommand> for MessagePackCodec {
    type Error = io::Error;

    fn encode(&mut self, item: AgentCommand, dst: &mut BytesMut) -> Result<(), Self::Error> {
        let bytes = rmp_serde::to_vec_named(&item).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidData, format!("msgpack encode error: {}", e))
        })?;
        dst.put_u32(bytes.len() as u32);
        dst.extend_from_slice(&bytes);
        Ok(())
    }
}

/// Response codec (AgentResponse from Neovim)
pub struct MessagePackResponseCodec;

impl Decoder for MessagePackResponseCodec {
    type Item = AgentResponse;
    type Error = io::Error;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        if src.len() < 4 {
            return Ok(None);
        }

        let len = {
            let mut buf = &src[..4];
            buf.get_u32() as usize
        };

        if src.len() < 4 + len {
            return Ok(None);
        }

        src.advance(4);
        let payload = src.split_to(len);

        match rmp_serde::from_slice(&payload) {
            Ok(resp) => Ok(Some(resp)),
            Err(e) => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("msgpack response decode error: {}", e),
            )),
        }
    }
}
