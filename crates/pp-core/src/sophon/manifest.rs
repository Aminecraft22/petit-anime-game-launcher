//! Manifest Sophon: protobuf compresso con zstd.
//!
//! Numeri di campo verificati con `protoc --decode_raw` su un manifest reale
//! di Petit Planet 1.0.0 (dicembre 2026).

use anyhow::{bail, Context, Result};
use md5::{Digest, Md5};
use prost::Message;

use crate::api::{self, ManifestInfo};

#[derive(Clone, PartialEq, Message)]
pub struct Manifest {
    #[prost(message, repeated, tag = "1")]
    pub assets: Vec<Asset>,
}

#[derive(Clone, PartialEq, Message)]
pub struct Asset {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(message, repeated, tag = "2")]
    pub chunks: Vec<Chunk>,
    /// 0 = file, altro = cartella.
    #[prost(uint32, tag = "3")]
    pub asset_type: u32,
    #[prost(uint64, tag = "4")]
    pub size: u64,
    #[prost(string, tag = "5")]
    pub md5: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct Chunk {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub decompressed_md5: String,
    #[prost(uint64, tag = "3")]
    pub offset: u64,
    #[prost(uint64, tag = "4")]
    pub compressed_size: u64,
    #[prost(uint64, tag = "5")]
    pub decompressed_size: u64,
    #[prost(uint64, tag = "6")]
    pub xxh64: u64,
    #[prost(string, tag = "7")]
    pub compressed_md5: String,
}

impl Asset {
    pub fn is_dir(&self) -> bool {
        self.asset_type != 0 && self.chunks.is_empty()
    }
}

/// Un manifest insieme alle informazioni per scaricarne i chunk.
#[derive(Debug, Clone)]
pub struct LoadedManifest {
    pub info: ManifestInfo,
    pub manifest: Manifest,
}

pub fn md5_hex(data: &[u8]) -> String {
    hex::encode(Md5::digest(data))
}

/// Decomprime (se serve), verifica il checksum e decodifica un manifest.
pub fn decode(raw: &[u8], info: &ManifestInfo) -> Result<Manifest> {
    if info.manifest_download.encryption != 0 {
        bail!("manifest {}: contenuto cifrato non supportato", info.matching_field);
    }
    let data = match info.manifest_download.compression {
        0 => raw.to_vec(),
        1 => zstd::stream::decode_all(raw).context("manifest: decompressione zstd")?,
        c => bail!("manifest: compressione {c} non supportata"),
    };
    let sum = md5_hex(&data);
    if !sum.eq_ignore_ascii_case(&info.manifest.checksum) {
        bail!("manifest {}: checksum {} atteso {}", info.manifest.id, sum, info.manifest.checksum);
    }
    Ok(Manifest::decode(data.as_slice())?)
}

pub async fn fetch(client: &reqwest::Client, info: &ManifestInfo) -> Result<LoadedManifest> {
    if info.manifest_download.encryption != 0 || info.chunk_download.encryption != 0 {
        bail!("manifest {}: contenuto cifrato non supportato", info.matching_field);
    }
    if !matches!(info.manifest_download.compression, 0 | 1) {
        bail!("manifest: compressione {} non supportata", info.manifest_download.compression);
    }
    let url = info.manifest_download.url(&info.manifest.id);
    let mut last_err = None;
    for attempt in 0..4u32 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(2u64.pow(attempt))).await;
        }
        let res = async {
            let raw = client.get(&url).send().await?.error_for_status()?.bytes().await?;
            decode(&raw, info)
        }
        .await;
        match res {
            Ok(manifest) => return Ok(LoadedManifest { info: info.clone(), manifest }),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap()).with_context(|| format!("download del manifest {url}"))
}

/// Scarica i manifest del gioco più quelli delle lingue voce richieste.
pub async fn fetch_for(
    client: &reqwest::Client,
    build: &api::Build,
    voice_languages: &[String],
) -> Result<Vec<LoadedManifest>> {
    if !build.manifests.iter().any(|info| info.matching_field == "game") {
        bail!("il build non contiene il manifest del gioco");
    }
    let mut out = Vec::new();
    for info in &build.manifests {
        let wanted = info.matching_field == "game"
            || voice_languages.iter().any(|l| l.eq_ignore_ascii_case(&info.matching_field));
        if wanted {
            out.push(fetch(client, info).await?);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Build, Download, ManifestFile, Stats};

    fn sample_manifest() -> Manifest {
        Manifest {
            assets: vec![
                Asset {
                    name: "a/b.bin".into(),
                    chunks: vec![Chunk {
                        name: "x_y".into(),
                        decompressed_md5: "d".into(),
                        offset: 10,
                        compressed_size: 3,
                        decompressed_size: 5,
                        xxh64: 1,
                        compressed_md5: "c".into(),
                    }],
                    asset_type: 0,
                    size: 15,
                    md5: "m".into(),
                },
                Asset {
                    name: "empty_dir".into(),
                    chunks: Vec::new(),
                    asset_type: 64,
                    size: 0,
                    md5: String::new(),
                },
            ],
        }
    }

    fn make_info(checksum: String, compression: u32, encryption: u32) -> ManifestInfo {
        ManifestInfo {
            matching_field: "game".into(),
            manifest: ManifestFile { id: "id1".into(), checksum },
            chunk_download: Download {
                url_prefix: "http://127.0.0.1:0".into(),
                url_suffix: String::new(),
                compression: 0,
                encryption: 0,
            },
            manifest_download: Download {
                url_prefix: "http://127.0.0.1:0".into(),
                url_suffix: String::new(),
                compression,
                encryption,
            },
            stats: Stats { compressed_size: 0, uncompressed_size: 0, file_count: 0 },
        }
    }

    #[test]
    fn roundtrip() {
        let m = sample_manifest();
        let bytes = m.encode_to_vec();
        assert_eq!(Manifest::decode(bytes.as_slice()).unwrap(), m);
    }

    #[test]
    fn decode_raw_and_zstd_and_errors() {
        let m = sample_manifest();
        let raw = m.encode_to_vec();
        let checksum = md5_hex(&raw);

        // Uncompressed (compression = 0) with uppercase checksum.
        let info_raw = make_info(checksum.to_uppercase(), 0, 0);
        assert_eq!(decode(&raw, &info_raw).unwrap(), m);

        // Zstd compressed (compression = 1).
        let compressed = zstd::stream::encode_all(raw.as_slice(), 1).unwrap();
        let info_zstd = make_info(checksum.clone(), 1, 0);
        assert_eq!(decode(&compressed, &info_zstd).unwrap(), m);

        // Bad checksum.
        let info_bad_md5 = make_info("00000000000000000000000000000000".into(), 0, 0);
        assert!(decode(&raw, &info_bad_md5).is_err());

        // Unsupported compression.
        let info_bad_comp = make_info(checksum.clone(), 2, 0);
        assert!(decode(&raw, &info_bad_comp).is_err());

        // Encrypted manifest rejected.
        let info_enc = make_info(checksum, 0, 1);
        assert!(decode(&raw, &info_enc).is_err());
    }

    #[test]
    fn asset_is_dir_logic() {
        let dir = Asset { name: "d".into(), chunks: vec![], asset_type: 64, size: 0, md5: String::new() };
        let empty_file = Asset { name: "f".into(), chunks: vec![], asset_type: 0, size: 0, md5: String::new() };
        let non_empty_typed = Asset {
            name: "x".into(),
            chunks: vec![Chunk {
                name: "c".into(),
                decompressed_md5: String::new(),
                offset: 0,
                compressed_size: 1,
                decompressed_size: 1,
                xxh64: 0,
                compressed_md5: String::new(),
            }],
            asset_type: 1,
            size: 1,
            md5: String::new(),
        };
        assert!(dir.is_dir());
        assert!(!empty_file.is_dir());
        assert!(!non_empty_typed.is_dir());
    }

    #[tokio::test]
    async fn fetch_for_fails_fast_when_game_manifest_missing() {
        let client = reqwest::Client::new();
        let voice = ManifestInfo { matching_field: "en-us".into(), ..make_info(String::new(), 0, 0) };
        let build = Build { build_id: "b1".into(), tag: "1.0.0".into(), manifests: vec![voice] };
        let err = fetch_for(&client, &build, &["en-us".into()]).await;
        assert!(err.is_err());
    }
}
