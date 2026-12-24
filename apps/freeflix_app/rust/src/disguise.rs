//! Some hosts put a tiny picture before each piece of video. Browsers' players
//! skip it; mpv and a saved file would only see the picture.

const PACKET: usize = 188;
/// The picture is never bigger than this.
pub(crate) const SEARCHED: usize = 64 << 10;

pub(crate) fn is_disguised(piece: &[u8]) -> bool {
    const PICTURES: [&[u8]; 4] = [b"\x89PNG", b"\xFF\xD8\xFF", b"GIF8", b"<"];
    let piece = piece.trim_ascii_start();
    PICTURES.iter().any(|start| piece.starts_with(start))
}

/// A web page or an error message sent in place of a piece of video. Video is
/// never made of plain characters only.
pub(crate) fn is_text(piece: &[u8]) -> bool {
    let start = &piece[..piece.len().min(64)];
    !start.is_empty()
        && start.iter().all(|byte| matches!(byte, b' '..=b'~' | b'\t' | b'\r' | b'\n' | 0x80..))
        && start.iter().filter(|byte| byte.is_ascii()).count() * 2 > start.len()
        && video_start(piece).is_none()
}

/// Where the video starts behind the picture. Four packets in a row: one byte
/// proves nothing.
pub(crate) fn video_start(piece: &[u8]) -> Option<usize> {
    let last = piece.len().checked_sub(3 * PACKET + 1)?;
    (0..=last.min(SEARCHED)).find(|start| (0..4).all(|packet| piece[start + packet * PACKET] == 0x47))
}

/// Vidzy signs its first playlist only; its own page adds the signature to
/// every address found inside. Other hosts write theirs in full.
pub(crate) fn with_signature(address: &str, body: String) -> String {
    let Some(query) = url::Url::parse(address)
        .ok()
        .filter(|url| url.host_str().is_some_and(|host| host.contains("vidzy.")))
        .filter(|url| url.path().contains("/hls/") && url.query_pairs().any(|(key, _)| key == "s"))
        .and_then(|url| url.query().map(str::to_string))
    else {
        return body;
    };
    let signed = |link: &str| {
        if link.is_empty() || link.contains("s=") {
            link.to_string()
        } else {
            format!("{link}{}{query}", if link.contains('?') { '&' } else { '?' })
        }
    };
    body.lines()
        .map(|line| {
            if !line.starts_with('#') {
                return signed(line);
            }
            // The sound of a film in several languages has its own list.
            let link = line.split_once("URI=\"").and_then(|(before, rest)| {
                let (link, after) = rest.split_once('"')?;
                Some(format!("{before}URI=\"{}\"{after}", signed(link)))
            });
            link.unwrap_or_else(|| line.to_string())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signature_of_vidzy_follows_every_address() {
        let list = "#EXTM3U\nv/index.m3u8\nb.ts?x=1\nc.ts?s=k\n#EXT-X-MEDIA:URI=\"a0/i.m3u8\",NAME=\"VF\"".to_string();
        assert_eq!(
            with_signature("https://u14.vidzy.org/hls/a/master.m3u8?s=T&e=9", list.clone()),
            "#EXTM3U\nv/index.m3u8?s=T&e=9\nb.ts?x=1&s=T&e=9\nc.ts?s=k\n#EXT-X-MEDIA:URI=\"a0/i.m3u8?s=T&e=9\",NAME=\"VF\""
        );
        for other in ["https://h.org/hls/m.m3u8?s=T", "https://u14.vidzy.org/px/a/m.m3u8"] {
            assert_eq!(with_signature(other, list.clone()), list);
        }
    }

    #[test]
    fn the_video_is_found_behind_the_picture() {
        let mut video = vec![0u8; PACKET * 5];
        video.iter_mut().step_by(PACKET).for_each(|byte| *byte = 0x47);
        let mut piece = b"\x89PNG\r\n\x1a\n G G".to_vec();
        let picture = piece.len();
        piece.extend(&video);
        assert!(is_disguised(&piece) && !is_disguised(&video));
        assert!(!is_text(&piece) && !is_text(&video) && !is_text(b"\0\0\0\x20ftypisom"));
        assert!(is_text(b"<html>") && is_text(b"{\"error\":\"expired\"}") && !is_text(b""));
        assert_eq!(video_start(&piece), Some(picture));
        assert_eq!(video_start(&video), Some(0));
        assert_eq!(video_start(b"\x89PNG only a picture"), None);
        assert_eq!(video_start(&[0u8; 4000]), None);
    }
}
