//! Les morceaux de texte produits token par token peuvent couper un caractère
//! UTF-8 en deux (accents, emojis). Ce tampon ne laisse sortir que du texte valide.

#[derive(Default)]
pub(crate) struct Utf8Buffer {
    pending: Vec<u8>,
}

impl Utf8Buffer {
    /// Ajoute des octets et renvoie la partie déjà décodable.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        match std::str::from_utf8(&self.pending) {
            Ok(s) => {
                let out = s.to_owned();
                self.pending.clear();
                out
            }
            Err(e) => {
                let valid = e.valid_up_to();
                // Séquence invalide (et pas seulement incomplète) : on la remplace.
                let cut = match e.error_len() {
                    Some(bad) => valid + bad,
                    None => valid,
                };
                let mut out = String::from_utf8_lossy(&self.pending[..cut]).into_owned();
                self.pending.drain(..cut);
                if e.error_len().is_some() {
                    out.push_str(&self.push(&[]));
                }
                out
            }
        }
    }

    /// Vide ce qui reste (caractère incomplet remplacé par �).
    pub(crate) fn flush(&mut self) -> String {
        let out = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Utf8Buffer;

    #[test]
    fn split_accent_is_rejoined() {
        let bytes = "été".as_bytes();
        let mut b = Utf8Buffer::default();
        let mut out = String::new();
        for byte in bytes {
            out.push_str(&b.push(std::slice::from_ref(byte)));
        }
        out.push_str(&b.flush());
        assert_eq!(out, "été");
    }

    #[test]
    fn invalid_byte_is_replaced() {
        let mut b = Utf8Buffer::default();
        assert_eq!(b.push(&[b'a', 0xff, b'b']), "a\u{fffd}b");
    }
}
