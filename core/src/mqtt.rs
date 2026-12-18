//! Kanal içinden küçük bir MQTT 3.1.1 istemcisi: bağlan, abone ol, yayınla, gelenleri oku (QoS 0). Kimlik
//! eşleştirmeden gelir; CONNECT'teki kullanıcı adı ve parola sunucuda yok sayılır.

use crate::error::{Error, Result};
use crate::remote::{Remote, Stream, StreamWriter};
use std::time::Duration;

/// Gelen yayın.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub topic: String,
    pub payload: Vec<u8>,
    pub retain: bool,
}

/// MQTT oturumu: yayınlayan uç ([`MqttWriter`], klonlanabilir) ve okuyan uç ([`Mqtt::poll`]).
pub struct Mqtt {
    stream: Stream,
    pub writer: MqttWriter,
}

#[derive(Clone)]
pub struct MqttWriter {
    stream: StreamWriter,
}

fn str16(s: &str, out: &mut Vec<u8>) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

/// Sabit başlık + kalan uzunluk + gövde.
pub fn packet(header: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![header];
    let mut len = body.len();
    loop {
        let mut b = (len % 128) as u8;
        len /= 128;
        if len > 0 {
            b |= 0x80;
        }
        out.push(b);
        if len == 0 {
            break;
        }
    }
    out.extend_from_slice(body);
    out
}

/// Tamponun başındaki paket: (başlık, gövde, toplam boy); eksikse `None`.
pub fn parse_packet(buf: &[u8]) -> Result<Option<(u8, &[u8], usize)>> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let (mut len, mut mul, mut i) = (0usize, 1usize, 1usize);
    loop {
        let Some(&b) = buf.get(i) else { return Ok(None) };
        len += (b & 0x7F) as usize * mul;
        i += 1;
        if b & 0x80 == 0 {
            break;
        }
        mul *= 128;
        if i > 4 {
            return Err(Error::new("MQTT paketi bozuk"));
        }
    }
    if buf.len() < i + len {
        return Ok(None);
    }
    Ok(Some((buf[0], &buf[i..i + len], i + len)))
}

impl Mqtt {
    /// `mqtt` akışını açar ve bağlanır (CONNACK bekler).
    pub fn connect(remote: &Remote, client_id: &str) -> Result<Mqtt> {
        let mut stream = remote.open("mqtt")?;
        let mut body = Vec::new();
        str16("MQTT", &mut body);
        // Sürüm 4, temiz oturum; canlı tutma 0 (kanalın kendi PING'i var).
        body.extend_from_slice(&[4, 0x02, 0, 0]);
        str16(client_id, &mut body);
        stream.writer.write(&packet(0x10, &body))?;
        if !stream.fill(4, Duration::from_secs(15))? {
            return Err(Error::new("MQTT yanıt vermedi"));
        }
        let b = stream.buffered();
        if b[0] != 0x20 || b[3] != 0 {
            return Err(Error::new(format!("MQTT bağlantıyı reddetti (kod {})", b[3])));
        }
        stream.consume(4);
        let writer = MqttWriter { stream: stream.writer.clone() };
        Ok(Mqtt { stream, writer })
    }

    /// Sıradaki yayın; [`timeout`] içinde gelmezse `Ok(None)`. Bağlantı kapandıysa hata.
    pub fn poll(&mut self, timeout: Duration) -> Result<Option<Message>> {
        loop {
            if let Some((header, body, total)) = parse_packet(self.stream.buffered())? {
                let message = if header >> 4 == 3 {
                    let qos = (header >> 1) & 3;
                    if body.len() < 2 {
                        return Err(Error::new("MQTT paketi bozuk"));
                    }
                    let tlen = u16::from_be_bytes([body[0], body[1]]) as usize;
                    let start = 2 + tlen + if qos > 0 { 2 } else { 0 };
                    if body.len() < start {
                        return Err(Error::new("MQTT paketi bozuk"));
                    }
                    let topic = String::from_utf8_lossy(&body[2..2 + tlen]).into_owned();
                    Some(Message { topic, payload: body[start..].to_vec(), retain: header & 1 == 1 })
                } else {
                    None // SUBACK, PINGRESP …
                };
                self.stream.consume(total);
                if message.is_some() {
                    return Ok(message);
                }
                continue;
            }
            let need = self.stream.buffered().len() + 1;
            if !self.stream.fill(need, timeout)? {
                return Ok(None);
            }
        }
    }
}

impl MqttWriter {
    pub fn subscribe(&self, filter: &str) -> Result<()> {
        let mut body = vec![0, 1];
        str16(filter, &mut body);
        body.push(0);
        self.stream.write(&packet(0x82, &body))
    }

    pub fn publish(&self, topic: &str, payload: &[u8], retain: bool) -> Result<()> {
        if topic.is_empty() || topic.contains('+') || topic.contains('#') {
            return Err(Error::new("Konu boş olamaz ve joker (+, #) içeremez"));
        }
        let mut body = Vec::new();
        str16(topic, &mut body);
        body.extend_from_slice(payload);
        self.stream.write(&packet(if retain { 0x31 } else { 0x30 }, &body))
    }

    pub fn disconnect(&self) {
        let _ = self.stream.write(&[0xE0, 0]);
        self.stream.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_round_trip() {
        let body = vec![9u8; 300];
        let p = packet(0x30, &body);
        assert_eq!(&p[..3], &[0x30, 0xAC, 0x02]);
        let (h, b, total) = parse_packet(&p).unwrap().unwrap();
        assert_eq!((h, b.len(), total), (0x30, 300, p.len()));
        assert!(parse_packet(&p[..100]).unwrap().is_none());
    }
}
