# Benchmarks

- Data: 13 synthetic datasets (modeled on Web APIs, with schemas) and 15 real-world datasets (the JSON files of the simdjson benchmarks)
- Compression: gzip 6 / brotli 5 / zstd 3. For "sent one by one" data, each message is encoded and compressed separately and the sizes are summed
- Speed: Node.js v22.23.5 and Rust (a shared 2-core machine; median of 5 to 7 runs; expect variation of some tens of percent)
- For every format, the decoded value was checked against the original data (Protocol Buffers semantically: proto3 cannot tell a default value such as 0 or "" from a missing field)
- "WP" = WirePack. Sizes are relative to JSON (smaller is better)

## Summary (geometric mean of the size, relative to JSON)

| Format | Synthetic (13) | Real-world (15) |
|---|---:|---:|
| JSON + gzip | 22.2% | 15.5% |
| JSON + brotli | 20.4% | 12.6% |
| MessagePack | 85.1% | 80.5% |
| MessagePack (records) | 62.1% | 52.7% |
| CBOR | 86.6% | 82.0% |
| Protobuf | 59.9% | 45.2% |
| Protobuf + gzip (gRPC) | 21.0% | 12.3% |
| WirePack Dynamic | 28.3% | 30.9% |
| WirePack Dynamic + zstd | 16.2% | 11.5% |
| WirePack Dynamic + brotli | 15.0% | 10.5% |
| WirePack Schema | 24.5% | 27.8% |
| WirePack Schema + zstd | 14.6% | 11.9% |
| WirePack Schema + brotli | 13.7% | 11.0% |

## Formats under the same compression

Every format compressed the same way (or not at all), so the format itself is compared. Geometric mean of the size relative to uncompressed JSON, over the datasets each format can encode (Protobuf and WirePack Schema need a schema).

| Format | Uncompressed | gzip | brotli | zstd |
|---|---:|---:|---:|---:|
| JSON | 100.0% | 18.3% | 15.8% | 18.0% |
| MessagePack | 82.6% | 18.8% | 16.0% | 18.1% |
| MessagePack (records) | 56.9% | 17.6% | 15.4% | 17.1% |
| CBOR | 84.1% | 18.8% | 16.0% | 18.1% |
| Protobuf | 53.8% | 17.1% | 15.9% | 17.3% |
| WirePack Dynamic | 29.7% | 13.5% | 12.4% | 13.5% |
| WirePack Schema | 26.0% | 13.3% | 12.4% | 13.3% |

| Compression | WirePack is the smallest | Exceptions (smallest format) |
|---|---:|---|
| Uncompressed | 28 of 28 | - |
| gzip | 27 of 28 | Real: Amazon cell phones (tabular) (JSON) |
| brotli | 25 of 28 | Real: Canada borders (coordinates) (CBOR), Real: Google Maps API (MessagePack (records)), Real: Amazon cell phones (tabular) (JSON) |
| zstd | 25 of 28 | Real: Canada borders (coordinates) (CBOR), Real: Google Maps API (MessagePack (records)), Real: Amazon cell phones (tabular) (JSON) |

## Size (relative to JSON)

| Data | JSON | gzip | brotli | MsgPack | MsgPack (records) | CBOR | Protobuf | Protobuf + gzip | WP Dynamic | WP Dynamic + zstd | WP Dynamic + brotli | WP Schema | WP Schema + zstd | WP Schema + brotli | Smallest |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| E-commerce product list (200 items) | 73.5 KB | 18.1% | 16.8% | 82.8% | 52.7% | 83.9% | 55.1% | 18.1% | 24.2% | 14.5% | 12.7% | 24.1% | 14.2% | 12.4% | WP Schema + brotli |
| Access logs (500 entries) | 172.5 KB | 15.9% | 14.8% | 88.8% | 66.7% | 89.7% | 69.2% | 16.3% | 23.1% | 12.8% | 11.6% | 23.0% | 13.1% | 11.5% | WP Schema + brotli |
| Chat messages (200) | 83.3 KB | 7.4% | 6.7% | 88.3% | 66.5% | 89.9% | 68.1% | 7.8% | 21.4% | 5.3% | 5.0% | 21.3% | 5.2% | 4.9% | WP Schema + brotli |
| Server time-series metrics (1,440 points) | 204.1 KB | 21.7% | 21.8% | 78.4% | 36.4% | 79.8% | 38.1% | 20.0% | 13.8% | 12.4% | 11.8% | 13.7% | 12.3% | 11.7% | WP Schema + brotli |
| Store search on a map (200 places) | 50.2 KB | 21.5% | 20.4% | 84.6% | 49.5% | 86.0% | 51.7% | 23.6% | 28.5% | 18.3% | 16.5% | 28.3% | 18.3% | 16.4% | WP Schema + brotli |
| Events with different fields by type (300) | 40.3 KB | 19.6% | 18.5% | 82.4% | 57.0% | 84.7% | 60.8% | 19.2% | 44.6% | 19.2% | 18.1% | 20.8% | 14.8% | 13.7% | WP Schema + brotli |
| Random IDs and tokens (300, worst case) | 64.3 KB | 53.7% | 53.5% | 90.7% | 77.1% | 91.6% | 78.3% | 53.7% | 74.7% | 51.8% | 47.0% | 74.7% | 51.8% | 47.0% | WP Schema + brotli |
| Small response (one profile) | 0.3 KB | 92.9% | 78.8% | 84.5% | 86.5% | 85.9% | 55.6% | 60.6% | 85.2% | 83.8% | 74.1% | 51.2% | 52.5% | 52.5% | WP Schema |
| Music track list (100) | 39.2 KB | 15.7% | 14.2% | 82.2% | 47.7% | 83.2% | 48.0% | 15.0% | 14.2% | 9.2% | 8.8% | 13.9% | 9.0% | 8.6% | WP Schema + brotli |
| Japanese news articles (100) | 54.7 KB | 10.3% | 9.3% | 90.3% | 71.1% | 91.1% | 71.9% | 10.8% | 48.3% | 7.3% | 6.8% | 48.1% | 7.2% | 6.8% | WP Schema + brotli |
| Deep nesting (GraphQL-like, 5 levels) | 37.2 KB | 9.8% | 8.9% | 87.2% | 62.3% | 89.8% | 64.7% | 9.8% | 8.4% | 6.0% | 5.6% | 8.1% | 5.8% | 5.4% | WP Schema + brotli |
| Stock candles (1,000 one-minute bars) | 82.1 KB | 21.1% | 19.6% | 86.5% | 72.3% | 88.9% | 76.8% | 22.3% | 11.9% | 8.3% | 8.0% | 11.9% | 8.3% | 8.0% | WP Schema + brotli |
| Small notifications sent one by one (500) | 97.8 KB | 95.6% | 80.3% | 80.8% | 83.8% | 82.9% | 55.2% | 65.2% | 80.4% | 84.7% | 77.3% | 48.7% | 53.0% | 50.2% | WP Schema |
| Real: Twitter search results | 456.0 KB | 9.7% | 7.6% | 86.0% | 47.8% | 86.8% | 48.0% | 9.1% | 20.3% | 8.0% | 7.0% | 19.8% | 7.9% | 6.8% | WP Schema + brotli |
| Real: Twitter timeline | 39.9 KB | 19.2% | 18.2% | 84.1% | 45.8% | 84.8% | 40.9% | 18.0% | 33.5% | 17.6% | 16.7% | 31.0% | 16.5% | 15.7% | WP Schema + brotli |
| Real: GitHub events | 52.1 KB | 17.7% | 15.8% | 91.8% | 80.2% | 92.5% | 76.2% | 17.2% | 60.4% | 17.4% | 15.9% | 47.2% | 13.9% | 12.8% | WP Schema + brotli |
| Real: Ticket sales catalog | 488.6 KB | 3.4% | 1.9% | 68.5% | 23.0% | 72.8% | - | - | 7.9% | 1.6% | 1.3% | - | - | - | WP Dynamic + brotli |
| Real: Canada borders (coordinates) | 2041.2 KB | 26.2% | 23.2% | 50.6% | 50.6% | 50.5% | - | - | 45.2% | 21.8% | 19.8% | 45.2% | 21.8% | 19.8% | CBOR + brotli |
| Real: Google Summer of Code | 2998.1 KB | 33.2% | 13.0% | 97.5% | 92.7% | 97.8% | - | - | 35.8% | 13.2% | 12.2% | - | - | - | WP Dynamic + brotli |
| Real: 3D mesh (number arrays) | 627.6 KB | 28.2% | 27.6% | 59.5% | 59.5% | 59.6% | - | - | 43.3% | 20.6% | 19.4% | 43.3% | 20.4% | 19.4% | WP Dynamic + brotli |
| Real: 3D model (number arrays) | 1786.2 KB | 22.2% | 20.8% | 82.0% | 73.2% | 84.0% | - | - | 29.5% | 15.9% | 15.3% | 29.5% | 15.9% | 15.2% | WP Schema + brotli |
| Real: Instrument data | 105.8 KB | 2.9% | 2.2% | 78.1% | 9.9% | 80.8% | 7.4% | 1.7% | 7.0% | 2.2% | 2.0% | 4.2% | 1.7% | 1.6% | WP Schema + brotli |
| Real: Jenkins plugin list | 520.5 KB | 22.3% | 19.7% | 89.3% | 66.6% | 90.0% | - | - | 46.7% | 18.6% | 16.8% | - | - | - | WP Dynamic + brotli |
| Real: Apache build list | 92.4 KB | 10.9% | 10.4% | 88.8% | 75.0% | 90.9% | 77.5% | 13.6% | 40.2% | 8.7% | 8.0% | 40.0% | 8.6% | 7.9% | WP Schema + brotli |
| Real: Random users | 450.7 KB | 14.9% | 12.6% | 82.4% | 58.3% | 85.1% | 62.8% | 13.5% | 13.9% | 7.5% | 6.5% | 13.9% | 7.3% | 6.5% | WP Dynamic + brotli |
| Real: Papers (5,000) | 8387.1 KB | 40.2% | 35.6% | 93.4% | 81.3% | 93.7% | 81.4% | 40.2% | 77.5% | 33.3% | 31.6% | 77.4% | 34.6% | 33.0% | WP Dynamic + brotli |
| Real: Google Maps API | 11.5 KB | 15.7% | 13.6% | 75.9% | 35.8% | 81.1% | 39.5% | 14.9% | 25.9% | 14.4% | 13.7% | 25.4% | 13.9% | 13.5% | MessagePack (records) + brotli |
| Real: Amazon cell phones (tabular) | 271.2 KB | 17.5% | 16.2% | 97.1% | 97.1% | 97.2% | - | - | 92.0% | 18.9% | 16.2% | - | - | - | brotli |

Among all measured configurations (every format, with or without compression), a WirePack variant is the smallest in 25 of 28 datasets. The table shows a selection of the columns; `wirepack-js/bench/compare_results.json` has them all.

## Speed (Node.js, encode / decode in µs)

| Data | JSON | gzip | brotli | MsgPack (records) | CBOR | Protobuf | Protobuf + gzip | WP Dynamic | WP Dynamic + brotli | WP Dynamic (WASM) | WP Schema | WP Schema + brotli |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| E-commerce product list (200 items) | 376 / 396 | 1629 / 543 | 2383 / 815 | 261 / 177 | 323 / 349 | 171 / 343 | 944 / 474 | 477 / 271 | 1463 / 534 | 1522 / 930 | 640 / 307 | 1096 / 594 |
| Access logs (500 entries) | 651 / 305 | 1990 / 977 | 3960 / 939 | 785 / 177 | 641 / 575 | 407 / 397 | 2002 / 717 | 907 / 583 | 2278 / 787 | 1539 / 1288 | 1259 / 990 | 3071 / 1249 |
| Chat messages (200) | 419 / 398 | 1063 / 431 | 992 / 467 | 229 / 221 | 322 / 416 | 202 / 336 | 745 / 396 | 461 / 242 | 883 / 285 | 911 / 849 | 376 / 255 | 684 / 264 |
| Server time-series metrics (1,440 points) | 1262 / 942 | 6353 / 1215 | 5643 / 1081 | 532 / 168 | 894 / 920 | 454 / 369 | 3696 / 898 | 1668 / 662 | 2145 / 849 | 3979 / 2008 | 2028 / 835 | 1887 / 901 |
| Store search on a map (200 places) | 246 / 315 | 1048 / 273 | 1006 / 341 | 154 / 115 | 246 / 264 | 112 / 150 | 501 / 208 | 381 / 173 | 742 / 266 | 522 / 510 | 479 / 275 | 745 / 311 |
| Events with different fields by type (300) | 83 / 110 | 482 / 146 | 759 / 157 | 164 / 60 | 248 / 243 | 234 / 108 | 481 / 165 | 464 / 304 | 1091 / 394 | 725 / 660 | 381 / 314 | 670 / 404 |
| Random IDs and tokens (300, worst case) | 115 / 74 | 1577 / 299 | 1928 / 298 | 354 / 60 | 280 / 164 | 135 / 183 | 1422 / 403 | 381 / 365 | 1865 / 551 | 447 / 316 | 336 / 374 | 1506 / 497 |
| Small response (one profile) | 3 / 1 | 23 / 10 | 27 / 12 | 2 / 2 | 1 / 2 | 1 / 1 | 20 / 8 | 8 / 5 | 43 / 14 | 5 / 5 | 2 / 3 | 31 / 10 |
| Music track list (100) | 151 / 138 | 755 / 183 | 712 / 195 | 209 / 50 | 216 / 182 | 103 / 108 | 349 / 151 | 358 / 122 | 573 / 157 | 636 / 452 | 304 / 166 | 517 / 272 |
| Japanese news articles (100) | 143 / 334 | 707 / 413 | 994 / 290 | 141 / 240 | 347 / 539 | 179 / 266 | 596 / 323 | 591 / 213 | 997 / 278 | 639 / 581 | 291 / 224 | 572 / 278 |
| Deep nesting (GraphQL-like, 5 levels) | 107 / 196 | 342 / 199 | 507 / 267 | 175 / 99 | 174 / 183 | 113 / 147 | 331 / 179 | 232 / 103 | 406 / 124 | 397 / 643 | 266 / 108 | 327 / 131 |
| Stock candles (1,000 one-minute bars) | 573 / 292 | 3154 / 652 | 3220 / 679 | 391 / 167 | 501 / 301 | 423 / 373 | 2729 / 538 | 975 / 634 | 1174 / 805 | 1923 / 1878 | 967 / 523 | 1287 / 631 |
| Small notifications sent one by one (500) | 1638 / 471 | 14241 / 5635 | 22249 / 7062 | 701 / 777 | 559 / 656 | 447 / 398 | 14262 / 4261 | 3914 / 1206 | 24744 / 7984 | 2797 / 2249 | 806 / 1991 | 18053 / 7433 |
| Real: Twitter search results | 1816 / 2309 | 4662 / 3473 | 5878 / 3127 | 1609 / 1316 | 2613 / 3303 | 1599 / 1458 | 3378 / 1677 | 3575 / 1575 | 5916 / 2185 | 5384 / 4406 | 1978 / 1381 | 5489 / 2765 |
| Real: Twitter timeline | 97 / 98 | 429 / 166 | 700 / 194 | 155 / 96 | 161 / 153 | 82 / 71 | 309 / 135 | 471 / 261 | 1298 / 218 | 485 / 515 | 274 / 174 | 795 / 273 |
| Real: GitHub events | 124 / 101 | 613 / 244 | 1036 / 209 | 134 / 101 | 155 / 155 | 173 / 218 | 807 / 259 | 547 / 274 | 1768 / 486 | 494 / 352 | 507 / 299 | 1226 / 458 |
| Real: Ticket sales catalog | 3134 / 2767 | 5596 / 2973 | 4458 / 2681 | 2082 / 907 | 3086 / 3020 | - | - | 5735 / 2145 | 5882 / 2137 | 6879 / 5956 | - | - |
| Real: Canada borders (coordinates) | 16140 / 12011 | 79622 / 17391 | 81988 / 17709 | 4308 / 3732 | 5027 / 3178 | - | - | 18675 / 6460 | 52333 / 9706 | 27896 / 23828 | 11539 / 6314 | 46544 / 11596 |
| Real: Google Summer of Code | 10571 / 7469 | 96806 / 20179 | 63764 / 14149 | 2774 / 2503 | 4031 / 4716 | - | - | 14088 / 2024 | 56444 / 6749 | 18610 / 14708 | - | - |
| Real: 3D mesh (number arrays) | 3681 / 2615 | 32668 / 4403 | 23126 / 4816 | 918 / 1190 | 1995 / 1069 | - | - | 7682 / 2173 | 15010 / 3590 | 9537 / 10093 | 8867 / 3813 | 13775 / 4426 |
| Real: 3D model (number arrays) | 14336 / 11583 | 84939 / 15158 | 66982 / 18906 | 5410 / 4758 | 10845 / 7266 | - | - | 54822 / 15844 | 71595 / 23580 | 34428 / 28973 | 48270 / 19653 | 58320 / 20430 |
| Real: Instrument data | 217 / 226 | 569 / 305 | 583 / 308 | 443 / 96 | 702 / 603 | 147 / 242 | 229 / 245 | 688 / 429 | 884 / 476 | 1685 / 1022 | 403 / 387 | 666 / 453 |
| Real: Jenkins plugin list | 2214 / 2083 | 10052 / 3397 | 11680 / 3256 | 3231 / 1396 | 2196 / 2022 | - | - | 4933 / 2696 | 11983 / 3858 | 10150 / 6294 | - | - |
| Real: Apache build list | 173 / 169 | 1116 / 301 | 1041 / 263 | 384 / 133 | 405 / 321 | 266 / 344 | 998 / 421 | 913 / 466 | 1408 / 529 | 875 / 911 | 544 / 663 | 1106 / 795 |
| Real: Random users | 1909 / 2732 | 8289 / 3219 | 9816 / 3351 | 2267 / 1416 | 2589 / 2666 | 1416 / 2778 | 5909 / 3730 | 5283 / 1577 | 6988 / 1674 | 5535 / 5145 | 3717 / 2701 | 7342 / 2959 |
| Real: Papers (5,000) | 37288 / 29863 | 251157 / 64591 | 457714 / 74123 | 21854 / 11664 | 36664 / 44319 | 19574 / 67028 | 245249 / 95526 | 96163 / 61405 | 500461 / 90653 | 117605 / 92535 | 75149 / 66112 | 451012 / 82658 |
| Real: Google Maps API | 31 / 41 | 105 / 55 | 170 / 52 | 62 / 23 | 75 / 59 | 54 / 31 | 141 / 64 | 128 / 86 | 215 / 79 | 215 / 197 | 99 / 84 | 144 / 73 |
| Real: Amazon cell phones (tabular) | 1017 / 804 | 4855 / 1309 | 5851 / 1483 | 411 / 348 | 463 / 388 | - | - | 2555 / 780 | 6625 / 1266 | 2144 / 2551 | - | - |

## Speed (Node.js, geometric mean of the time with JSON = 1)

| Format | Synthetic: encode | Synthetic: decode | Real-world: encode | Real-world: decode |
|---|---:|---:|---:|---:|
| JSON + gzip | 5.11x | 2.02x | 4.60x | 1.61x |
| JSON + brotli | 6.35x | 2.20x | 5.11x | 1.59x |
| MessagePack (records) | 0.90x | 0.58x | 0.78x | 0.51x |
| CBOR | 1.07x | 1.30x | 1.03x | 0.99x |
| Protobuf | 0.68x | 0.88x | 0.96x | 1.18x |
| Protobuf + gzip (gRPC) | 3.90x | 1.75x | 3.48x | 1.62x |
| WirePack Dynamic | 2.11x | 1.28x | 2.68x | 1.17x |
| WirePack Dynamic + brotli | 5.04x | 2.10x | 5.59x | 1.60x |
| WirePack Dynamic (WASM) | 3.18x | 3.22x | 3.30x | 3.05x |
| WirePack Schema | 1.62x | 1.47x | 2.18x | 1.55x |
| WirePack Schema + brotli | 4.17x | 2.19x | 4.97x | 2.01x |
| WirePack Dynamic + zstd | 3.60x | 2.20x | 3.55x | 1.52x |
| WirePack Schema (WASM) | 3.02x | 3.56x | 3.83x | 3.04x |

## Speed (Rust, including conversion from and to serde_json::Value, encode / decode in µs)

| Data | JSON | gzip | brotli | MsgPack | WP Dynamic | WP Dynamic + zstd | WP Schema | WP Schema + zstd |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| ec_products | 104 / 414 | 1487 / 517 | 2189 / 590 | 70 / 368 | 83 / 316 | 192 / 419 | 123 / 368 | 215 / 416 |
| access_logs | 183 / 639 | 3283 / 1456 | 3799 / 1186 | 119 / 717 | 220 / 705 | 369 / 789 | 318 / 648 | 399 / 725 |
| chat_messages | 75 / 362 | 616 / 377 | 1461 / 384 | 52 / 288 | 91 / 286 | 139 / 322 | 117 / 378 | 188 / 342 |
| metrics | 311 / 1056 | 10393 / 1668 | 7860 / 1736 | 282 / 1158 | 279 / 764 | 366 / 967 | 507 / 955 | 526 / 1215 |
| places | 91 / 258 | 1391 / 403 | 1213 / 497 | 38 / 205 | 64 / 199 | 132 / 231 | 88 / 210 | 205 / 315 |
| events | 52 / 275 | 809 / 304 | 959 / 312 | 46 / 197 | 105 / 224 | 196 / 295 | 184 / 507 | 215 / 529 |
| random_ids | 66 / 188 | 2019 / 407 | 2726 / 546 | 41 / 223 | 62 / 127 | 156 / 332 | 71 / 155 | 170 / 276 |
| profile | 0 / 1 | 14 / 9 | 43 / 14 | 0 / 1 | 1 / 1 | 20 / 27 | 1 / 2 | 24 / 28 |
| music_tracks | 53 / 322 | 642 / 301 | 913 / 317 | 35 / 206 | 59 / 195 | 136 / 224 | 69 / 235 | 120 / 360 |
| news_articles | 59 / 263 | 649 / 322 | 790 / 283 | 29 / 165 | 58 / 178 | 106 / 216 | 62 / 174 | 144 / 236 |
| nested_graphql | 40 / 130 | 309 / 225 | 530 / 336 | 30 / 156 | 50 / 245 | 92 / 212 | 51 / 260 | 122 / 218 |
| stock_candles | 151 / 473 | 4195 / 671 | 2815 / 766 | 114 / 455 | 145 / 583 | 208 / 729 | 175 / 577 | 205 / 862 |
| notifications | 145 / 350 | 8025 / 5200 | 26840 / 6025 | 165 / 335 | 345 / 455 | 11450 / 12760 | 340 / 850 | 12775 / 15085 |
| amazon_cellphones | 273 / 656 | 5657 / 1455 | 7617 / 1893 | 87 / 566 | 298 / 782 | 1437 / 1052 | - | - |
| apache_builds | 106 / 400 | 1513 / 595 | 1909 / 766 | 62 / 306 | 131 / 326 | 291 / 460 | 190 / 269 | 339 / 350 |
| canada | 3685 / 8160 | 102656 / 14345 | 89108 / 14825 | 1077 / 6841 | 2624 / 6544 | 10549 / 8016 | 1048 / 4417 | 8184 / 5586 |
| citm_catalog | 992 / 4552 | 4494 / 3673 | 3869 / 4004 | 901 / 3232 | 902 / 2562 | 932 / 2941 | - | - |
| github_events | 52 / 207 | 837 / 301 | 1088 / 365 | 23 / 181 | 122 / 213 | 284 / 264 | 104 / 243 | 218 / 259 |
| google_maps_api_response | 15 / 60 | 129 / 96 | 293 / 168 | 17 / 69 | 18 / 70 | 60 / 138 | 20 / 63 | 54 / 100 |
| gsoc-2018 | 2187 / 4237 | 132371 / 18254 | 70285 / 9780 | 967 / 3553 | 2428 / 3133 | 9887 / 5063 | - | - |
| instruments | 143 / 1000 | 893 / 969 | 1175 / 1061 | 121 / 577 | 210 / 650 | 211 / 549 | 170 / 453 | 236 / 521 |
| marine_ik | 5103 / 11042 | 91990 / 15977 | 72592 / 18949 | 2479 / 13417 | 6873 / 11049 | 8989 / 15418 | 7526 / 11950 | 9173 / 8518 |
| mesh | 1452 / 2296 | 34763 / 3874 | 35587 / 5025 | 600 / 2237 | 636 / 2280 | 2039 / 2665 | 508 / 1160 | 2006 / 1542 |
| random | 709 / 3682 | 11040 / 4071 | 9526 / 3352 | 736 / 2429 | 1086 / 2301 | 2066 / 3915 | 1840 / 3121 | 1760 / 2214 |
| semanticscholar-corpus | 17568 / 50219 | 318080 / 78655 | 513156 / 116296 | 15892 / 51415 | 33678 / 39443 | 91233 / 45810 | 42476 / 26259 | 118290 / 42321 |
| twitter | 564 / 2113 | 5361 / 3121 | 8112 / 2674 | 403 / 2461 | 964 / 2644 | 1943 / 3004 | 1341 / 2195 | 1856 / 2468 |
| twitter_timeline | 38 / 240 | 650 / 251 | 760 / 278 | 31 / 144 | 103 / 205 | 199 / 261 | 67 / 209 | 207 / 210 |
| update-center | 837 / 3290 | 14668 / 4102 | 13502 / 5084 | 625 / 3809 | 2102 / 2522 | 3835 / 3270 | - | - |

## About "-" for real-world data (inferred schemas)

Protobuf and WirePack Schema need a schema. The real-world data has none, so schemas were inferred from the data with `wirepack generate --infer`. Datasets whose shape a schema cannot express cannot be measured with either format, and Protobuf cannot express lists of lists (series of coordinates, ...) either.

| Data | WirePack Schema | Protobuf | Why not |
|---|:-:|:-:|---|
| amazon_cellphones | - | - | each row is an array of mixed types (a tuple) |
| apache_builds | yes | yes |  |
| canada | yes | - | lists of lists (not expressible in Protobuf) |
| citm_catalog | - | - | maps keyed by IDs (areaNames, ...) |
| github_events | yes | yes |  |
| google_maps_api_response | yes | yes |  |
| gsoc-2018 | - | - | the root is a map keyed by numbers |
| instruments | yes | yes |  |
| marine_ik | yes | - | lists of lists (not expressible in Protobuf) |
| mesh | yes | - | lists of lists (not expressible in Protobuf) |
| random | yes | yes |  |
| semanticscholar-corpus | yes | yes |  |
| twitter | yes | yes |  |
| twitter_timeline | yes | yes |  |
| update-center | - | - | plugins is a map keyed by plugin names |

## Rust (directly from and to structs)

Structs generated from the schemas, compared across serde_json, rmp-serde (MessagePack), ciborium (CBOR), prost (Protocol Buffers) and WirePack. Every format was checked to round-trip.

| Format | Synthetic: size | Synthetic: encode | Synthetic: decode | Real-world: size | Real-world: encode | Real-world: decode |
|---|---:|---:|---:|---:|---:|---:|
| JSON | 100.0% | 1.00x | 1.00x | 100.0% | 1.00x | 1.00x |
| JSON + gzip | 21.1% | 19.47x | 2.34x | 15.4% | 17.14x | 1.66x |
| JSON + brotli | 19.4% | 28.02x | 2.82x | 13.8% | 19.77x | 1.91x |
| JSON + zstd | 21.9% | 3.58x | 2.09x | 15.6% | 2.90x | 1.30x |
| MessagePack | 84.2% | 0.62x | 0.66x | 79.9% | 0.49x | 0.51x |
| CBOR | 83.8% | 0.58x | 1.50x | 78.1% | 0.60x | 1.18x |
| Protobuf | 56.5% | 0.18x | 0.45x | 44.5% | 0.27x | 0.39x |
| Protobuf + gzip (gRPC) | 20.0% | 12.69x | 1.35x | 12.1% | 8.50x | 0.82x |
| Protobuf + zstd | 20.2% | 2.10x | 1.09x | 12.0% | 1.66x | 0.59x |
| WirePack Dynamic | 25.1% | 2.21x | 0.84x | 30.4% | 2.52x | 0.50x |
| WirePack Schema | 23.1% | 0.48x | 0.65x | 28.6% | 0.58x | 0.34x |
| WirePack Schema + zstd | 13.8% | 1.44x | 1.26x | 11.8% | 1.74x | 0.57x |
| WirePack Schema + brotli | 12.9% | 8.99x | 1.82x | 11.0% | 9.71x | 0.97x |

(Size relative to JSON; times are geometric means with serde_json = 1.)

### Per dataset (size relative to JSON / encode µs / decode µs)

| Data | JSON | MessagePack | Protobuf | Protobuf + gzip (gRPC) | WirePack Schema | WirePack Schema + zstd |
|---|---:|---:|---:|---:|---:|---:|
| E-commerce product list (200 items) | 100.0% / 77 / 199 | 82.9% / 76 / 155 | 55.1% / 16 / 103 | 18.0% / 876 / 206 | 24.1% / 45 / 144 | 14.2% / 98 / 178 |
| Access logs (500 entries) | 100.0% / 178 / 399 | 88.8% / 105 / 349 | 69.2% / 36 / 224 | 16.6% / 2533 / 507 | 23.0% / 102 / 288 | 13.1% / 179 / 458 |
| Chat messages (200) | 100.0% / 67 / 171 | 88.3% / 50 / 173 | 68.1% / 12 / 106 | 7.8% / 541 / 176 | 21.3% / 60 / 159 | 5.2% / 85 / 177 |
| Server time-series metrics (1,440 points) | 100.0% / 310 / 464 | 79.0% / 188 / 228 | 38.0% / 57 / 86 | 19.9% / 4235 / 316 | 13.7% / 94 / 58 | 12.3% / 127 / 101 |
| Store search on a map (200 places) | 100.0% / 60 / 190 | 84.8% / 35 / 88 | 51.7% / 10 / 59 | 23.5% / 520 / 165 | 28.3% / 41 / 55 | 18.3% / 76 / 85 |
| Events with different fields by type (300) | 100.0% / 85 / 218 | 69.5% / 62 / 158 | 28.5% / 13 / 85 | 9.3% / 447 / 142 | 9.8% / 40 / 155 | 7.0% / 68 / 178 |
| Random IDs and tokens (300, worst case) | 100.0% / 62 / 116 | 90.7% / 24 / 74 | 78.3% / 9 / 64 | 55.5% / 1681 / 333 | 74.7% / 12 / 55 | 51.8% / 68 / 142 |
| Small response (one profile) | 100.0% / 0 / 1 | 84.5% / 0 / 0 | 55.6% / 0 / 0 | 63.3% / 13 / 4 | 51.2% / 0 / 1 | 52.5% / 6 / 6 |
| Music track list (100) | 100.0% / 42 / 113 | 82.3% / 29 / 75 | 48.0% / 9 / 54 | 15.0% / 252 / 86 | 13.9% / 21 / 75 | 9.0% / 42 / 93 |
| Japanese news articles (100) | 100.0% / 44 / 118 | 90.3% / 22 / 77 | 71.9% / 8 / 76 | 10.7% / 420 / 128 | 48.1% / 23 / 89 | 7.2% / 54 / 140 |
| Deep nesting (GraphQL-like, 5 levels) | 100.0% / 37 / 103 | 87.2% / 22 / 77 | 64.7% / 17 / 64 | 9.9% / 184 / 92 | 8.1% / 20 / 89 | 5.8% / 35 / 104 |
| Stock candles (1,000 one-minute bars) | 100.0% / 155 / 305 | 88.4% / 65 / 125 | 76.1% / 20 / 71 | 21.5% / 3873 / 184 | 11.8% / 81 / 245 | 8.2% / 99 / 433 |
| Small notifications sent one by one (500) | 100.0% / 122 / 203 | 80.8% / 127 / 143 | 55.2% / 25 / 94 | 66.3% / 6400 / 1845 | 48.7% / 74 / 311 | 53.0% / 2168 / 2751 |
| Real: Apache build list | 100.0% / 86 / 244 | 88.8% / 49 / 212 | 77.5% / 20 / 180 | 13.7% / 1515 / 341 | 40.0% / 70 / 146 | 8.6% / 144 / 168 |
| Real: Canada borders (coordinates) | 100.0% / 2955 / 6124 | 50.6% / 888 / 1918 | - | - | 45.2% / 682 / 1963 | 21.6% / 6632 / 4870 |
| Real: GitHub events | 100.0% / 71 / 208 | 88.9% / 22 / 89 | 69.4% / 10 / 69 | 15.4% / 671 / 168 | 43.0% / 47 / 85 | 12.7% / 171 / 196 |
| Real: Google Maps API | 100.0% / 14 / 56 | 75.9% / 10 / 20 | 39.5% / 5 / 22 | 14.8% / 72 / 34 | 25.4% / 11 / 16 | 13.9% / 24 / 30 |
| Real: Instrument data | 100.0% / 109 / 228 | 78.1% / 92 / 209 | 7.4% / 26 / 36 | 1.7% / 94 / 53 | 4.2% / 26 / 39 | 1.7% / 41 / 56 |
| Real: 3D model (number arrays) | 100.0% / 5057 / 6187 | 96.4% / 1410 / 2044 | - | - | 47.0% / 2820 / 1926 | 17.7% / 4992 / 2802 |
| Real: 3D mesh (number arrays) | 100.0% / 1075 / 1344 | 67.3% / 354 / 366 | - | - | 42.3% / 276 / 238 | 20.0% / 1270 / 551 |
| Real: Random users | 100.0% / 487 / 1592 | 82.4% / 317 / 1179 | 62.8% / 125 / 951 | 13.8% / 7451 / 1897 | 13.9% / 676 / 765 | 7.3% / 936 / 958 |
| Real: Papers (5,000) | 100.0% / 7091 / 28901 | 93.4% / 3947 / 14724 | 81.4% / 2773 / 15224 | 40.7% / 264843 / 52960 | 77.4% / 5493 / 10807 | 34.5% / 64556 / 17543 |
| Real: Twitter search results | 100.0% / 414 / 1269 | 85.6% / 232 / 950 | 47.1% / 124 / 415 | 8.8% / 3573 / 818 | 19.4% / 315 / 591 | 7.7% / 729 / 714 |
| Real: Twitter timeline | 100.0% / 35 / 87 | 83.9% / 20 / 53 | 40.2% / 11 / 28 | 17.4% / 254 / 76 | 30.5% / 30 / 39 | 16.2% / 71 / 68 |

## Browser (client side)

Headless Chromium (158.0.0.0), fetching from a local HTTP server; the time until the JavaScript object is ready (median, ms). gzip / brotli / zstd are sent as HTTP Content-Encoding and decompressed by the browser itself. Network and CPU throttling use the same mechanism as Chrome DevTools.

### PC, no network limit

| Data | gzip | brotli | MessagePack + brotli | Protobuf + brotli | WP Dynamic + brotli | WirePack Schema (uncompressed) | WP Schema + brotli | WP Schema + zstd |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Small response (one profile) | 2.4 | 2.3 | 2.8 | 2.1 | 2.2 | 2.6 | 2.1 | 2.1 |
| Music track list (100) | 3.1 | 3.0 | 3.8 | 3.3 | 3.3 | 3.1 | 2.4 | 2.4 |
| E-commerce product list (200 items) | 3.0 | 4.9 | 3.1 | 3.2 | 3.6 | 2.7 | 2.9 | 2.8 |
| Japanese news articles (100) | 2.7 | 3.2 | 3.9 | 2.4 | 2.5 | 3.0 | 3.0 | 3.5 |
| Stock candles (1,000 one-minute bars) | 2.8 | 3.6 | 2.8 | 2.8 | 3.7 | 3.0 | 3.2 | 3.0 |
| Deep nesting (GraphQL-like, 5 levels) | 2.3 | 2.6 | 3.3 | 2.6 | 2.6 | 2.4 | 2.4 | 1.8 |
| Real: Twitter search results | 6.4 | 7.9 | 10.3 | 6.0 | 6.7 | 6.1 | 5.6 | 4.9 |
| Real: Canada borders (coordinates) | 27.6 | 31.5 | 19.5 | - | 16.5 | 13.3 | 16.8 | 13.0 |
| Geometric mean (JSON + brotli = 1) | 0.85 | 1.00 | 0.99 | 0.84 | 0.85 | 0.79 | 0.77 | 0.71 |

### PC, 4G (10 Mbps, 40 ms round trip)

| Data | gzip | brotli | MessagePack + brotli | Protobuf + brotli | WP Dynamic + brotli | WirePack Schema (uncompressed) | WP Schema + brotli | WP Schema + zstd |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Small response (one profile) | 45.2 | 45.6 | 44.8 | 45.5 | 45.5 | 45.0 | 45.9 | 46.3 |
| Music track list (100) | 50.6 | 49.4 | 49.4 | 48.0 | 48.1 | 49.0 | 49.6 | 47.7 |
| E-commerce product list (200 items) | 57.0 | 57.3 | 56.7 | 56.8 | 53.5 | 59.4 | 53.3 | 54.2 |
| Japanese news articles (100) | 48.1 | 49.1 | 49.3 | 49.1 | 47.7 | 68.1 | 48.1 | 48.2 |
| Stock candles (1,000 one-minute bars) | 58.7 | 61.2 | 58.9 | 58.0 | 51.3 | 54.7 | 51.3 | 50.6 |
| Deep nesting (GraphQL-like, 5 levels) | 48.1 | 48.9 | 49.5 | 48.3 | 47.6 | 47.5 | 45.9 | 46.7 |
| Real: Twitter search results | 93.2 | 79.7 | 82.8 | 79.2 | 74.1 | 125.4 | 75.2 | 77.0 |
| Real: Canada borders (coordinates) | 531.7 | 510.5 | 439.8 | - | 450.4 | 833.6 | 439.1 | 424.8 |
| Geometric mean (JSON + brotli = 1) | 1.02 | 1.00 | 0.98 | 0.98 | 0.94 | 1.15 | 0.94 | 0.93 |

### Phone-class, 4G (CPU 4x slower, 10 Mbps, 40 ms round trip)

| Data | gzip | brotli | MessagePack + brotli | Protobuf + brotli | WP Dynamic + brotli | WirePack Schema (uncompressed) | WP Schema + brotli | WP Schema + zstd |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Small response (one profile) | 50.5 | 50.1 | 52.6 | 51.1 | 54.6 | 51.0 | 51.8 | 51.5 |
| Music track list (100) | 54.9 | 55.0 | 53.9 | 54.2 | 52.8 | 52.9 | 55.3 | 53.7 |
| E-commerce product list (200 items) | 63.5 | 64.1 | 62.2 | 62.6 | 59.5 | 68.9 | 58.7 | 62.3 |
| Japanese news articles (100) | 54.4 | 55.9 | 59.4 | 59.6 | 55.8 | 74.3 | 56.0 | 56.3 |
| Stock candles (1,000 one-minute bars) | 66.9 | 67.5 | 64.7 | 65.1 | 56.6 | 59.5 | 58.4 | 58.7 |
| Deep nesting (GraphQL-like, 5 levels) | 55.7 | 58.9 | 54.5 | 55.2 | 53.9 | 55.3 | 53.4 | 55.0 |
| Real: Twitter search results | 102.5 | 96.4 | 109.8 | 94.0 | 92.2 | 138.3 | 88.8 | 89.1 |
| Real: Canada borders (coordinates) | 612.3 | 585.5 | 459.6 | - | 459.6 | 883.4 | 457.2 | 455.8 |
| Geometric mean (JSON + brotli = 1) | 1.00 | 1.00 | 0.98 | 0.99 | 0.93 | 1.12 | 0.93 | 0.93 |

### Phone-class, slow network (CPU 4x slower, 1.6 Mbps, 150 ms round trip)

| Data | gzip | brotli | MessagePack + brotli | Protobuf + brotli | WP Dynamic + brotli | WirePack Schema (uncompressed) | WP Schema + brotli | WP Schema + zstd |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Small response (one profile) | 163.2 | 164.3 | 163.6 | 165.2 | 163.4 | 162.8 | 166.8 | 164.8 |
| Music track list (100) | 194.9 | 186.9 | 180.6 | 186.7 | 180.1 | 187.6 | 181.6 | 178.9 |
| E-commerce product list (200 items) | 234.4 | 226.2 | 224.5 | 224.2 | 208.3 | 254.4 | 208.2 | 217.4 |
| Japanese news articles (100) | 187.3 | 187.1 | 188.5 | 186.3 | 180.3 | 295.9 | 178.1 | 182.2 |
| Stock candles (1,000 one-minute bars) | 246.4 | 246.4 | 240.2 | 239.4 | 198.7 | 210.8 | 197.8 | 193.6 |
| Deep nesting (GraphQL-like, 5 levels) | 180.6 | 181.4 | 182.5 | 177.9 | 172.8 | 179.1 | 168.1 | 170.8 |
| Real: Twitter search results | 405.1 | 357.7 | 381.2 | 354.0 | 327.3 | 634.9 | 331.0 | 351.2 |
| Real: Canada borders (coordinates) | 2979.9 | 2654.6 | 2264.6 | - | 2271.8 | 4935.2 | 2272.4 | 2483.7 |
| Geometric mean (JSON + brotli = 1) | 1.04 | 1.00 | 0.98 | 0.99 | 0.92 | 1.22 | 0.92 | 0.94 |

### Decoding only (PC, from already fetched data, ms)

| Data | JSON.parse | MessagePack | Protobuf | WirePack Dynamic | WirePack Schema |
|---|---:|---:|---:|---:|---:|
| Small response (one profile) | 0.000 | 0.001 | 0.001 | 0.003 | 0.003 |
| Music track list (100) | 0.062 | 0.213 | 0.150 | 0.108 | 0.132 |
| E-commerce product list (200 items) | 0.179 | 0.408 | 0.268 | 0.273 | 0.306 |
| Japanese news articles (100) | 0.051 | 0.263 | 0.241 | 0.193 | 0.179 |
| Stock candles (1,000 one-minute bars) | 0.210 | 0.447 | 0.203 | 0.452 | 0.572 |
| Deep nesting (GraphQL-like, 5 levels) | 0.068 | 0.231 | 0.135 | 0.096 | 0.102 |
| Real: Twitter search results | 0.605 | 3.112 | 1.359 | 1.194 | 1.987 |
| Real: Canada borders (coordinates) | 5.100 | 2.306 | - | 4.000 | 3.800 |
