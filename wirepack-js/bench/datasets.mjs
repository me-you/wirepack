// Generates the synthetic datasets modeled on Web APIs (JSON + WirePack Schema + Protocol Buffers schema)
// Output: benchmarks/data/synth/<name>.json, <name>.wpsc, <name>.proto (and index.json)
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, "../..");
const out = path.join(repo, "benchmarks/data/synth");
fs.mkdirSync(out, { recursive: true });

let seed = 20261207;
const rnd = () => ((seed ^= seed << 13), (seed ^= seed >>> 17), (seed ^= seed << 5), (seed >>> 0) / 4294967296);
const int = (a, b) => a + Math.floor(rnd() * (b - a + 1));
const pick = (xs) => xs[Math.floor(rnd() * xs.length)];
const hex = (n) => Array.from({ length: n }, () => "0123456789abcdef"[int(0, 15)]).join("");
const uuid = () => `${hex(8)}-${hex(4)}-4${hex(3)}-${pick(["8", "9", "a", "b"])}${hex(3)}-${hex(12)}`;
const b64 = (n) => Array.from({ length: n }, () => pick([..."ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"])).join("");
const iso = (ms, withMs = false) => {
  const s = new Date(ms).toISOString();
  return withMs ? s : s.slice(0, 19) + "Z";
};
const JA = ["新作", "限定", "人気", "おすすめ", "送料無料", "国産", "高品質", "軽量", "防水", "大容量", "春の", "定番", "訳あり", "セット", "ギフト"];
const NOUN = ["Tシャツ", "スニーカー", "リュック", "マグカップ", "イヤホン", "腕時計", "ノート", "ボールペン", "タオル", "コーヒー豆", "炊飯器", "ケーブル", "傘", "財布", "帽子"];
const SENT = ["了解です！", "明日の会議は10時からでお願いします。", "資料ありがとうございます、確認します。", "いいですね👍", "ちょっと遅れます🙏",
  "このバグ、再現手順わかりますか？", "デプロイ完了しました。", "お疲れさまでした！", "PR出したのでレビューお願いします。", "了解", "あとで電話します",
  "昨日のリリースで決済画面のエラー率が少し上がっているので、ログを見てもらえますか？原因がわかったら共有します。"];

const datasets = [];
function add(name, title, top, data, wpsc, proto) {
  fs.writeFileSync(path.join(out, `${name}.json`), JSON.stringify(data));
  fs.writeFileSync(path.join(out, `${name}.wpsc`), wpsc.trim() + "\n");
  fs.writeFileSync(path.join(out, `${name}.proto`), `syntax = "proto3";\n` + proto.trim() + "\n");
  datasets.push({ name, title, top });
}

// 1) E-commerce product list (prices, stock, image URLs, Japanese product names)
{
  const sellers = Array.from({ length: 12 }, (_, i) => ({ id: 3000 + i * 7, name: `ショップ${"ABCDEFGHIJKL"[i]}` }));
  const cats = ["fashion", "shoes", "bags", "kitchen", "audio", "watch", "stationery", "home", "food", "appliance"];
  const items = Array.from({ length: 200 }, () => {
    const price = int(5, 300) * 100 - pick([0, 0, 2, 20]);
    return {
      id: int(10_000_000, 99_999_999),
      sku: `SKU-${hex(6).toUpperCase()}-${pick(["S", "M", "L", "XL", "F"])}`,
      name: `${pick(JA)}${pick(JA)} ${pick(NOUN)} ${pick(["ブラック", "ホワイト", "ネイビー", "グレー", ""])}`.trim(),
      price,
      sale_price: rnd() < 0.3 ? Math.round(price * 0.8) : null,
      category: pick(cats),
      tags: Array.from({ length: int(0, 4) }, () => pick(["sale", "new", "limited", "eco", "gift", "bestseller", "free_shipping"])),
      in_stock: rnd() < 0.85,
      stock: int(0, 500),
      rating: int(10, 50) / 10,
      review_count: int(0, 5000),
      image_url: `https://img.shop.example.jp/items/${hex(2)}/${hex(16)}.webp`,
      created_at: iso(Date.UTC(2025, 0, 1) + int(0, 600) * 86400000 + int(0, 86399) * 1000),
      seller: pick(sellers),
    };
  });
  add("ec_products", "E-commerce product list (200 items)", "ProductList", { total: 18342, page: 1, per_page: 200, items },
    `message Seller { id: i64 = 1; name: string = 2; }
message Product {
  id: i64 = 1; sku: string = 2; name: string = 3; price: i64 = 4; sale_price: i64? = 5; category: string = 6;
  tags: [string] = 7; in_stock: bool = 8; stock: i64 = 9; rating: f64 = 10; review_count: i64 = 11;
  image_url: string = 12; created_at: string = 13; seller: Seller = 14;
}
message ProductList { total: i64 = 1; page: i32 = 2; per_page: i32 = 3; items: [Product] = 4; }`,
    `message Seller { int64 id = 1; string name = 2; }
message Product {
  int64 id = 1; string sku = 2; string name = 3; int64 price = 4; optional int64 sale_price = 5; string category = 6;
  repeated string tags = 7; bool in_stock = 8; int64 stock = 9; double rating = 10; int64 review_count = 11;
  string image_url = 12; string created_at = 13; Seller seller = 14;
}
message ProductList { int64 total = 1; int32 page = 2; int32 per_page = 3; repeated Product items = 4; }`);
}

// 2) Access logs (timestamps in milliseconds, UUIDs, IPs, User-Agents)
{
  const uas = [
    "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36",
    "okhttp/4.12.0", "curl/8.5.0",
  ];
  const users = Array.from({ length: 40 }, uuid);
  let t = Date.UTC(2026, 11, 6, 9, 0, 0);
  const logs = Array.from({ length: 500 }, () => {
    t += int(1, 400);
    const m = pick(["GET", "GET", "GET", "POST", "PUT", "DELETE"]);
    const status = rnd() < 0.9 ? 200 : pick([201, 204, 301, 400, 401, 404, 500, 503]);
    return {
      ts: iso(t, true),
      level: status >= 500 ? "error" : status >= 400 ? "warn" : "info",
      method: m,
      path: pick([`/api/v1/users/${int(1, 99999)}`, `/api/v1/orders/${int(100000, 999999)}/items`, "/api/v1/search", "/healthz", `/api/v1/products/${int(1, 5000)}`]),
      status,
      latency_ms: int(1, 120000) / 100,
      bytes: int(0, 50000),
      user_id: rnd() < 0.2 ? null : pick(users),
      request_id: uuid(),
      ip: `${pick(["10.0", "192.168", "172.16"])}.${int(0, 255)}.${int(1, 254)}`,
      user_agent: pick(uas),
    };
  });
  add("access_logs", "Access logs (500 entries)", "LogBatch", { service: "api-gateway", region: "ap-northeast-1", logs },
    `message LogEntry {
  ts: string = 1; level: string = 2; method: string = 3; path: string = 4; status: i32 = 5; latency_ms: f64 = 6;
  bytes: i64 = 7; user_id: string? = 8; request_id: string = 9; ip: string = 10; user_agent: string = 11;
}
message LogBatch { service: string = 1; region: string = 2; logs: [LogEntry] = 3; }`,
    `message LogEntry {
  string ts = 1; string level = 2; string method = 3; string path = 4; int32 status = 5; double latency_ms = 6;
  int64 bytes = 7; optional string user_id = 8; string request_id = 9; string ip = 10; string user_agent = 11;
}
message LogBatch { string service = 1; string region = 2; repeated LogEntry logs = 3; }`);
}

// 3) Chat messages (Japanese text, string IDs, reactions)
{
  const members = Array.from({ length: 8 }, (_, i) => ({
    id: String(1100000000000000000n + BigInt(int(1, 9e8))),
    name: pick(["田中", "佐藤", "鈴木", "高橋", "伊藤", "渡辺", "山本", "中村"]) + ["さん", "", "（PM）", "（デザイン）"][i % 4],
    avatar_url: `https://cdn.chat.example.com/avatars/${hex(32)}.png`,
  }));
  let id = 1734567890123456789n;
  let t = Date.UTC(2026, 11, 6, 1, 0, 0);
  const messages = Array.from({ length: 200 }, () => {
    id += BigInt(int(1000, 9_000_000_000));
    t += int(5, 600) * 1000;
    return {
      id: String(id),
      channel_id: "1300000000000000001",
      author: pick(members),
      content: Array.from({ length: int(1, 3) }, () => pick(SENT)).join(" "),
      timestamp: iso(t, true),
      edited_at: rnd() < 0.1 ? iso(t + int(10, 3600) * 1000, true) : null,
      reactions: Array.from({ length: rnd() < 0.7 ? 0 : int(1, 3) }, () => ({ emoji: pick(["👍", "🎉", "🙏", "😂", "👀", "✅"]), count: int(1, 9) })),
      reply_to: rnd() < 0.2 ? String(id - BigInt(int(1000, 9e8))) : null,
    };
  });
  add("chat_messages", "Chat messages (200)", "MessagePage", { channel_id: "1300000000000000001", has_more: true, messages },
    `message User { id: string = 1; name: string = 2; avatar_url: string = 3; }
message Reaction { emoji: string = 1; count: i32 = 2; }
message ChatMessage {
  id: string = 1; channel_id: string = 2; author: User = 3; content: string = 4; timestamp: string = 5;
  edited_at: string? = 6; reactions: [Reaction] = 7; reply_to: string? = 8;
}
message MessagePage { channel_id: string = 1; has_more: bool = 2; messages: [ChatMessage] = 3; }`,
    `message User { string id = 1; string name = 2; string avatar_url = 3; }
message Reaction { string emoji = 1; int32 count = 2; }
message ChatMessage {
  string id = 1; string channel_id = 2; User author = 3; string content = 4; string timestamp = 5;
  optional string edited_at = 6; repeated Reaction reactions = 7; optional string reply_to = 8;
}
message MessagePage { string channel_id = 1; bool has_more = 2; repeated ChatMessage messages = 3; }`);
}

// 4) Time-series metrics (mostly numbers)
{
  let ts = 1765000000;
  let cpu = 35, mem = 60;
  const points = Array.from({ length: 1440 }, () => {
    ts += 60;
    cpu = Math.min(100, Math.max(0, cpu + (rnd() - 0.5) * 8));
    mem = Math.min(100, Math.max(0, mem + (rnd() - 0.5) * 1.5));
    return {
      ts,
      cpu: Math.round(cpu * 100) / 100,
      mem: Math.round(mem * 10) / 10,
      load1: Math.round((cpu / 25 + rnd()) * 100) / 100,
      disk_read: int(0, 2_000_000),
      disk_write: int(0, 5_000_000),
      net_in: int(10_000, 90_000_000),
      net_out: int(10_000, 40_000_000),
      healthy: rnd() < 0.995,
    };
  });
  add("metrics", "Server time-series metrics (1,440 points)", "Series", { host: "web-03.prod.example.internal", interval_sec: 60, points },
    `message Point { ts: i64 = 1; cpu: f64 = 2; mem: f64 = 3; load1: f64 = 4; disk_read: i64 = 5; disk_write: i64 = 6; net_in: i64 = 7; net_out: i64 = 8; healthy: bool = 9; }
message Series { host: string = 1; interval_sec: i32 = 2; points: [Point] = 3; }`,
    `message Point { int64 ts = 1; double cpu = 2; double mem = 3; double load1 = 4; int64 disk_read = 5; int64 disk_write = 6; int64 net_in = 7; int64 net_out = 8; bool healthy = 9; }
message Series { string host = 1; int32 interval_sec = 2; repeated Point points = 3; }`);
}

// 5) Store search on a map (latitude/longitude, addresses)
{
  const wards = ["渋谷区", "新宿区", "港区", "千代田区", "中央区", "品川区", "目黒区", "世田谷区"];
  const places = Array.from({ length: 200 }, (_, i) => ({
    id: `place_${b64(22)}`,
    name: `${pick(["カフェ", "ラーメン", "居酒屋", "ベーカリー", "書店", "ジム", "美容室", "コンビニ"])} ${pick(["さくら", "ひかり", "Blue", "Mori", "Tokyo", "銀杏", "Luna", "そら"])}${i % 3 === 0 ? "本店" : ""}`,
    lat: Math.round((35.62 + rnd() * 0.1) * 1e6) / 1e6,
    lng: Math.round((139.65 + rnd() * 0.12) * 1e6) / 1e6,
    address: `東京都${pick(wards)}${pick(["神南", "西新宿", "六本木", "丸の内", "銀座", "大崎", "中目黒", "三軒茶屋"])}${int(1, 5)}-${int(1, 30)}-${int(1, 20)}`,
    category: pick(["cafe", "restaurant", "bar", "bakery", "book_store", "gym", "beauty_salon", "convenience_store"]),
    rating: rnd() < 0.15 ? null : int(25, 50) / 10,
    user_ratings_total: int(0, 3000),
    open_now: rnd() < 0.7,
    price_level: rnd() < 0.3 ? null : int(1, 4),
    distance_m: int(50, 5000),
  }));
  add("places", "Store search on a map (200 places)", "PlaceSearch", { query: "近くのお店", center: { lat: 35.658, lng: 139.7016 }, results: places },
    `message LatLng { lat: f64 = 1; lng: f64 = 2; }
message Place {
  id: string = 1; name: string = 2; lat: f64 = 3; lng: f64 = 4; address: string = 5; category: string = 6;
  rating: f64? = 7; user_ratings_total: i64 = 8; open_now: bool = 9; price_level: i32? = 10; distance_m: i64 = 11;
}
message PlaceSearch { query: string = 1; center: LatLng = 2; results: [Place] = 3; }`,
    `message LatLng { double lat = 1; double lng = 2; }
message Place {
  string id = 1; string name = 2; double lat = 3; double lng = 4; string address = 5; string category = 6;
  optional double rating = 7; int64 user_ratings_total = 8; bool open_now = 9; optional int32 price_level = 10; int64 distance_m = 11;
}
message PlaceSearch { string query = 1; LatLng center = 2; repeated Place results = 3; }`);
}

// 6) Events with different fields by type (keys differ by row, hard to tabulate)
{
  let t = Date.UTC(2026, 11, 6, 0, 0, 0);
  const events = Array.from({ length: 300 }, () => {
    t += int(100, 60000);
    const type = pick(["page_view", "click", "purchase", "signup", "error"]);
    const e = { type, ts: iso(t, true), session: hex(16) };
    if (type === "page_view") Object.assign(e, { url: `https://www.example.jp/${pick(["", "products", "cart", "mypage", "help"])}`, referrer: rnd() < 0.5 ? "https://www.google.com/" : null, duration_ms: int(200, 120000) });
    if (type === "click") Object.assign(e, { element: pick(["buy_button", "nav_menu", "banner", "search_box"]), x: int(0, 1920), y: int(0, 1080) });
    if (type === "purchase") Object.assign(e, { order_id: `ORD-${int(100000, 999999)}`, amount: int(500, 50000), currency: "JPY", items: int(1, 8) });
    if (type === "signup") Object.assign(e, { method: pick(["email", "google", "apple", "line"]), campaign: rnd() < 0.4 ? `cmp_${hex(4)}` : null });
    if (type === "error") Object.assign(e, { message: pick(["TypeError: Cannot read properties of undefined (reading 'id')", "NetworkError when attempting to fetch resource.", "Timeout"]), code: int(1000, 1010) });
    return e;
  });
  add("events", "Events with different fields by type (300)", "EventBatch", { app: "web", events },
    `message Event {
  type: string = 1; ts: string = 2; session: string = 3;
  url: string? = 4; referrer: string? = 5; duration_ms: i64? = 6;
  element: string? = 7; x: i32? = 8; y: i32? = 9;
  order_id: string? = 10; amount: i64? = 11; currency: string? = 12; items: i32? = 13;
  method: string? = 14; campaign: string? = 15;
  message: string? = 16; code: i32? = 17;
}
message EventBatch { app: string = 1; events: [Event] = 2; }`,
    `message Event {
  string type = 1; string ts = 2; string session = 3;
  optional string url = 4; optional string referrer = 5; optional int64 duration_ms = 6;
  optional string element = 7; optional int32 x = 8; optional int32 y = 9;
  optional string order_id = 10; optional int64 amount = 11; optional string currency = 12; optional int32 items = 13;
  optional string method = 14; optional string campaign = 15;
  optional string message = 16; optional int32 code = 17;
}
message EventBatch { string app = 1; repeated Event events = 2; }`);
}

// 7) Random IDs and tokens only (the worst case for WirePack)
{
  const rows = Array.from({ length: 300 }, () => ({
    id: uuid(),
    parent_id: uuid(),
    token: b64(43),
    sha1: hex(40),
    nonce: int(0, 2 ** 31 - 1),
  }));
  add("random_ids", "Random IDs and tokens (300, worst case)", "Tokens", { rows },
    `message Row { id: string = 1; parent_id: string = 2; token: string = 3; sha1: string = 4; nonce: i64 = 5; }
message Tokens { rows: [Row] = 1; }`,
    `message Row { string id = 1; string parent_id = 2; string token = 3; string sha1 = 4; int64 nonce = 5; }
message Tokens { repeated Row rows = 1; }`);
}

// 8) Small response (a single object)
{
  const me = {
    id: 987654321,
    name: "山田 太郎",
    email: "taro.yamada@example.com",
    bio: "音楽とコーヒーが好きです。週末はライブに行きます。",
    follower_count: 1234,
    following_count: 567,
    created_at: "2023-04-01T09:30:00Z",
    settings: { theme: "dark", lang: "ja", push_enabled: true },
  };
  add("profile", "Small response (one profile)", "UserProfile", me,
    `message Settings { theme: string = 1; lang: string = 2; push_enabled: bool = 3; }
message UserProfile { id: i64 = 1; name: string = 2; email: string = 3; bio: string = 4; follower_count: i64 = 5; following_count: i64 = 6; created_at: string = 7; settings: Settings = 8; }`,
    `message Settings { string theme = 1; string lang = 2; bool push_enabled = 3; }
message UserProfile { int64 id = 1; string name = 2; string email = 3; string bio = 4; int64 follower_count = 5; int64 following_count = 6; string created_at = 7; Settings settings = 8; }`);
}

// 9) The music track data (for comparison)
{
  const data = JSON.parse(fs.readFileSync(path.join(repo, "benchmarks/samples/tracks_100.json"), "utf8"));
  const wpsc = fs.readFileSync(path.join(repo, "wirepack/tests/data/music.wpsc"), "utf8");
  const proto = fs.readFileSync(path.join(here, "music.proto"), "utf8").replace(/^syntax.*\n/, "");
  add("music_tracks", "Music track list (100)", "TrackList", data, wpsc, proto);
}

// 10) News articles with lots of Japanese (mostly longer Japanese text)
{
  const PHRASE = ["政府は", "新しい", "都内で", "大手企業が", "専門家によると", "今年の", "全国の", "来月から", "生成AIを使った", "地方の",
    "サービスを開始した", "検討を進めている", "過去最高を記録した", "注目が集まっている", "影響が広がっている", "実証実験を始める", "発表した", "見直しを決めた"];
  const SENT2 = ["関係者によると、今後数年で利用者は大きく増える見通しだという。", "一方で、費用や安全面を不安視する声もある。",
    "同社は年内にも対象地域を広げる方針だ。", "利用者からは「便利になった」という声が多く聞かれた。", "詳しい内容は来週の会見で説明される予定だ。",
    "専門家は「長期的な視点での検討が必要だ」と指摘している。", "背景には人手不足やコストの上昇がある。"];
  const authors = Array.from({ length: 15 }, (_, i) => ({ id: 500 + i, name: `${pick(["佐藤", "鈴木", "高橋", "田中", "伊藤", "渡辺", "山本"])} ${pick(["健", "美咲", "翔太", "陽菜", "大輔", "さくら"])}` }));
  let t = Date.UTC(2026, 11, 6, 23, 0, 0);
  const articles = Array.from({ length: 100 }, () => {
    t -= int(60, 3600) * 1000;
    const id = int(100000, 999999);
    return {
      id,
      title: `${pick(PHRASE)}${pick(PHRASE)}${pick(PHRASE)}`,
      summary: Array.from({ length: int(2, 4) }, () => pick(SENT2)).join(""),
      category: pick(["政治", "経済", "国際", "社会", "テクノロジー", "スポーツ", "エンタメ"]),
      tags: Array.from({ length: int(1, 4) }, () => pick(["AI", "選挙", "円安", "物価", "防災", "宇宙", "サッカー", "決算", "スマホ", "働き方"])),
      author: pick(authors),
      published_at: iso(t),
      view_count: int(100, 300000),
      comment_count: int(0, 800),
      is_premium: rnd() < 0.2,
      thumbnail_url: `https://news.example.jp/images/${id}/thumb.jpg`,
    };
  });
  add("news_articles", "Japanese news articles (100)", "ArticleList", { section: "top", articles },
    `message Author { id: i64 = 1; name: string = 2; }
message Article {
  id: i64 = 1; title: string = 2; summary: string = 3; category: string = 4; tags: [string] = 5; author: Author = 6;
  published_at: string = 7; view_count: i64 = 8; comment_count: i64 = 9; is_premium: bool = 10; thumbnail_url: string = 11;
}
message ArticleList { section: string = 1; articles: [Article] = 2; }`,
    `message Author { int64 id = 1; string name = 2; }
message Article {
  int64 id = 1; string title = 2; string summary = 3; string category = 4; repeated string tags = 5; Author author = 6;
  string published_at = 7; int64 view_count = 8; int64 comment_count = 9; bool is_premium = 10; string thumbnail_url = 11;
}
message ArticleList { string section = 1; repeated Article articles = 2; }`);
}

// 11) Deep nesting (like a GraphQL response: organization -> repositories -> issues -> comments)
{
  const users = Array.from({ length: 30 }, (_, i) => ({ login: `user${i}-${hex(3)}`, avatar_url: `https://avatars.example.com/u/${10000 + i}?v=4` }));
  const labels = [["bug", "d73a4a"], ["enhancement", "a2eeef"], ["question", "d876e3"], ["good first issue", "7057ff"], ["docs", "0075ca"]]
    .map(([name, color]) => ({ name, color }));
  let t = Date.UTC(2026, 9, 1);
  const repos = Array.from({ length: 6 }, (_, r) => ({
    name: `${pick(["api", "web", "mobile", "infra", "docs", "sdk"])}-${pick(["core", "server", "client", "tools"])}`,
    stars: int(10, 20000),
    is_private: rnd() < 0.3,
    issues: Array.from({ length: int(5, 15) }, (_, k) => ({
      number: 100 + r * 50 + k,
      title: pick(["ログイン後に画面が真っ白になる", "Add dark mode support", "タイムアウトの設定を変えたい", "Crash on startup when offline", "README の手順が古い", "Improve error messages"]),
      state: pick(["OPEN", "CLOSED"]),
      labels: Array.from({ length: int(0, 3) }, () => pick(labels)),
      author: pick(users),
      comments: Array.from({ length: int(0, 6) }, () => {
        t += int(60, 86400) * 1000;
        return { author: pick(users), body: pick(SENT), created_at: iso(t) };
      }),
    })),
  }));
  add("nested_graphql", "Deep nesting (GraphQL-like, 5 levels)", "Query",
    { data: { organization: { login: "example-inc", name: "Example Inc.", repositories: { total_count: repos.length, nodes: repos } } } },
    `message User { login: string = 1; avatar_url: string = 2; }
message Label { name: string = 1; color: string = 2; }
message Comment { author: User = 1; body: string = 2; created_at: string = 3; }
message Issue { number: i64 = 1; title: string = 2; state: string = 3; labels: [Label] = 4; author: User = 5; comments: [Comment] = 6; }
message Repo { name: string = 1; stars: i64 = 2; is_private: bool = 3; issues: [Issue] = 4; }
message RepoConn { total_count: i64 = 1; nodes: [Repo] = 2; }
message Org { login: string = 1; name: string = 2; repositories: RepoConn = 3; }
message Data { organization: Org = 1; }
message Query { data: Data = 1; }`,
    `message User { string login = 1; string avatar_url = 2; }
message Label { string name = 1; string color = 2; }
message Comment { User author = 1; string body = 2; string created_at = 3; }
message Issue { int64 number = 1; string title = 2; string state = 3; repeated Label labels = 4; User author = 5; repeated Comment comments = 6; }
message Repo { string name = 1; int64 stars = 2; bool is_private = 3; repeated Issue issues = 4; }
message RepoConn { int64 total_count = 1; repeated Repo nodes = 2; }
message Org { string login = 1; string name = 2; RepoConn repositories = 3; }
message Data { Org organization = 1; }
message Query { Data data = 1; }`);
}

// 12) Stock candles (1,000 one-minute bars; prices with 2 decimals and volumes)
{
  let price = 2345.5;
  let t = Date.UTC(2026, 11, 4, 0, 0, 0);
  const candles = Array.from({ length: 1000 }, () => {
    t += 60000;
    const o = price;
    const moves = Array.from({ length: 4 }, () => (int(-80, 80)) / 10);
    const c = Math.max(1, Math.round((o + moves[0] + moves[1]) * 10) / 10);
    const h = Math.round((Math.max(o, c) + Math.abs(moves[2])) * 10) / 10;
    const l = Math.round((Math.min(o, c) - Math.abs(moves[3])) * 10) / 10;
    price = c;
    return { t: iso(t), o, h, l, c, v: int(100, 50000) * 100 };
  });
  add("stock_candles", "Stock candles (1,000 one-minute bars)", "Candles", { symbol: "7203.T", interval: "1m", currency: "JPY", candles },
    `message Candle { t: string = 1; o: f64 = 2; h: f64 = 3; l: f64 = 4; c: f64 = 5; v: i64 = 6; }
message Candles { symbol: string = 1; interval: string = 2; currency: string = 3; candles: [Candle] = 4; }`,
    `message Candle { string t = 1; double o = 2; double h = 3; double l = 4; double c = 5; int64 v = 6; }
message Candles { string symbol = 1; string interval = 2; string currency = 3; repeated Candle candles = 4; }`);
}

// 13) Small notifications sent one by one (500 messages; each encoded separately and the totals compared)
{
  let t = Date.UTC(2026, 11, 6, 9, 0, 0);
  const people = Array.from({ length: 40 }, (_, i) => ({ id: 2000 + i, name: pick(["さくら", "Ken", "ゆうと", "Mio", "たかし", "Aya", "りょう"]) + i }));
  const lines = Array.from({ length: 500 }, (_, i) => {
    t += int(1, 300) * 1000;
    const type = pick(["like", "follow", "comment", "mention"]);
    return JSON.stringify({
      id: 9_000_000 + i,
      type,
      actor: pick(people),
      text: type === "comment" || type === "mention" ? pick(SENT) : null,
      target_url: `https://sns.example.jp/posts/${int(100000, 999999)}`,
      created_at: iso(t),
      read: rnd() < 0.4,
    });
  });
  const name = "notifications";
  fs.writeFileSync(path.join(out, `${name}.jsonl`), lines.join("\n") + "\n");
  fs.writeFileSync(path.join(out, `${name}.wpsc`), `message Actor { id: i64 = 1; name: string = 2; }
message Notification { id: i64 = 1; type: string = 2; actor: Actor = 3; text: string? = 4; target_url: string = 5; created_at: string = 6; read: bool = 7; }
`);
  fs.writeFileSync(path.join(out, `${name}.proto`), `syntax = "proto3";
message Actor { int64 id = 1; string name = 2; }
message Notification { int64 id = 1; string type = 2; Actor actor = 3; optional string text = 4; string target_url = 5; string created_at = 6; bool read = 7; }
`);
  datasets.push({ name, title: "Small notifications sent one by one (500)", top: "Notification", stream: true });
}

fs.writeFileSync(path.join(out, "index.json"), JSON.stringify(datasets, null, 2));
for (const d of datasets) {
  const size = fs.statSync(path.join(out, `${d.name}.${d.stream ? "jsonl" : "json"}`)).size;
  console.log(`${d.name.padEnd(14)} ${String(size).padStart(8)} B  ${d.title}`);
}
