//! Test data that looks like typical Web API responses, with the matching Protocol Buffers
//! definitions (prost derives).

use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
pub struct Album {
    #[prost(int64, tag = "1")]
    pub id: i64,
    #[prost(string, tag = "2")]
    pub name: String,
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
pub struct Track {
    #[prost(int64, tag = "1")]
    pub id: i64,
    #[prost(string, tag = "2")]
    pub title: String,
    #[prost(string, tag = "3")]
    pub artist: String,
    #[prost(message, optional, tag = "4")]
    pub album: Option<Album>,
    #[prost(int64, tag = "5")]
    pub duration_ms: i64,
    #[prost(int64, tag = "6")]
    pub play_count: i64,
    #[prost(bool, tag = "7")]
    pub is_liked: bool,
    #[prost(bool, tag = "8")]
    pub is_explicit: bool,
    #[prost(string, tag = "9")]
    pub genre: String,
    #[prost(string, repeated, tag = "10")]
    pub tags: Vec<String>,
    #[prost(int64, tag = "11")]
    pub created_at: i64,
    #[prost(string, tag = "12")]
    pub updated_at: String,
    #[prost(double, tag = "13")]
    pub rating: f64,
    #[prost(string, tag = "14")]
    pub thumbnail_url: String,
    #[prost(string, optional, tag = "15")]
    pub preview_url: Option<String>,
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
pub struct TrackList {
    #[prost(int64, tag = "1")]
    pub total: i64,
    #[prost(int32, tag = "2")]
    pub page: i32,
    #[prost(bool, tag = "3")]
    pub has_next: bool,
    #[prost(message, repeated, tag = "4")]
    pub items: Vec<Track>,
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
pub struct Settings {
    #[prost(string, tag = "1")]
    pub theme: String,
    #[prost(string, tag = "2")]
    pub lang: String,
    #[prost(bool, tag = "3")]
    pub push_enabled: bool,
}

#[derive(Clone, PartialEq, prost::Message, Serialize, Deserialize)]
pub struct UserProfile {
    #[prost(int64, tag = "1")]
    pub id: i64,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(string, tag = "3")]
    pub email: String,
    #[prost(string, tag = "4")]
    pub bio: String,
    #[prost(int64, tag = "5")]
    pub follower_count: i64,
    #[prost(int64, tag = "6")]
    pub following_count: i64,
    #[prost(string, tag = "7")]
    pub created_at: String,
    #[prost(message, optional, tag = "8")]
    pub settings: Option<Settings>,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[(self.next() % xs.len() as u64) as usize]
    }
}

const WORDS: &[&str] = &[
    "Blue",
    "Night",
    "Summer",
    "Love",
    "City",
    "Dream",
    "Rain",
    "Light",
    "Heart",
    "Star",
    "Moon",
    "Fire",
    "夜明け",
    "さくら",
    "未来",
    "風",
    "君と",
    "Tokyo",
    "Lights",
    "Forever",
    "Echo",
    "Run",
    "Wild",
    "Silent",
    "Golden",
    "Ocean",
    "Paper",
    "Glass",
    "Neon",
    "Midnight",
    "Sunrise",
    "Memory",
    "Again",
    "Home",
    "Road",
    "Sky",
    "Shadow",
    "Wave",
    "Free",
    "Gravity",
];
const ARTISTS: &[&str] = &[
    "YOASOBI",
    "Aimer",
    "King Gnu",
    "Official髭男dism",
    "Mrs. GREEN APPLE",
    "Ado",
    "Vaundy",
    "back number",
    "Taylor Swift",
    "The Weeknd",
    "Dua Lipa",
    "Ed Sheeran",
    "BTS",
    "NewJeans",
    "Billie Eilish",
    "Kenshi Yonezu",
    "Creepy Nuts",
    "milet",
    "Eve",
    "Tani Yuuki",
    "LiSA",
    "Perfume",
    "RADWIMPS",
    "Spitz",
    "Mr.Children",
    "Utada Hikaru",
    "SEKAI NO OWARI",
    "Fujii Kaze",
    "imase",
    "Bump of Chicken",
];
const GENRES: &[&str] = &["J-POP", "ROCK", "ANIME", "HIP-HOP", "K-POP", "R&B", "EDM", "JAZZ"];
const TAGS: &[&str] = &[
    "chill", "workout", "drive", "focus", "party", "sleep", "summer", "winter", "love", "sad", "happy", "acoustic",
    "live", "remix", "cover",
];

fn iso(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // civil_from_days
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

pub fn track_list(n: usize, seed: u64) -> TrackList {
    let mut r = Rng(seed);
    let base_ms: i64 = 1_760_000_000_000;
    let items = (0..n)
        .map(|i| {
            let id = 100_001 + i as i64;
            let artist_i = r.range(0, ARTISTS.len() as i64 - 1) as usize;
            let album_id = 5000 + artist_i as i64 * 10 + r.range(0, 3);
            let words = r.range(1, 3);
            let title = (0..words).map(|_| r.pick(WORDS)).collect::<Vec<_>>().join(" ");
            let ntags = r.range(0, 3);
            let tags = (0..ntags).map(|_| r.pick(TAGS).to_string()).collect();
            let created_at = base_ms + i as i64 * 3_600_000 + r.range(0, 3_599_999);
            let updated = created_at / 1000 + r.range(0, 86_400 * 30);
            Track {
                id,
                title,
                artist: ARTISTS[artist_i].to_string(),
                album: Some(Album { id: album_id, name: format!("{} Vol.{}", ARTISTS[artist_i], album_id % 10) }),
                duration_ms: r.range(150_000, 300_000),
                play_count: r.range(0, 5_000_000),
                is_liked: r.next() % 4 == 0,
                is_explicit: r.next() % 10 == 0,
                genre: r.pick(GENRES).to_string(),
                tags,
                created_at,
                updated_at: iso(updated),
                rating: r.range(0, 50) as f64 / 10.0,
                thumbnail_url: format!("https://cdn.example.com/img/{id}.jpg"),
                preview_url: if r.next() % 5 == 0 {
                    None
                } else {
                    Some(format!("https://cdn.example.com/preview/{id}.m4a"))
                },
            }
        })
        .collect();
    TrackList { total: 12_345, page: 1, has_next: true, items }
}

pub fn profile() -> UserProfile {
    UserProfile {
        id: 987_654_321,
        name: "山田 太郎".into(),
        email: "taro.yamada@example.com".into(),
        bio: "音楽とコーヒーが好きです。週末はライブに行きます。".into(),
        follower_count: 1_234,
        following_count: 567,
        created_at: "2023-04-01T09:30:00Z".into(),
        settings: Some(Settings { theme: "dark".into(), lang: "ja".into(), push_enabled: true }),
    }
}

// ---------- WirePack Schema declarations (same field numbers as the Protocol Buffers definitions) ----------
::wirepack::wirepack_struct!(Album { 1 => id: i64, 2 => name: String });
::wirepack::wirepack_struct!(Track {
    1 => id: i64,
    2 => title: String,
    3 => artist: String,
    4 => album: Option<Album>,
    5 => duration_ms: i64,
    6 => play_count: i64,
    7 => is_liked: bool,
    8 => is_explicit: bool,
    9 => genre: String,
    10 => tags: Vec<String>,
    11 => created_at: i64,
    12 => updated_at: String,
    13 => rating: f64,
    14 => thumbnail_url: String,
    15 => preview_url: Option<String>,
});
::wirepack::wirepack_struct!(TrackList { 1 => total: i64, 2 => page: i32, 3 => has_next: bool, 4 => items: Vec<Track> });
::wirepack::wirepack_struct!(Settings { 1 => theme: String, 2 => lang: String, 3 => push_enabled: bool });
::wirepack::wirepack_struct!(UserProfile {
    1 => id: i64,
    2 => name: String,
    3 => email: String,
    4 => bio: String,
    5 => follower_count: i64,
    6 => following_count: i64,
    7 => created_at: String,
    8 => settings: Option<Settings>,
});
