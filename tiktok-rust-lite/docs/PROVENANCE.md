# Provenance & Interoperability Inventory

This document records every source file, function, constant, protocol format, and recorded test dataset in this repository whose comments or metadata explicitly reference the official **TikTok LIVE Studio 1.41.2** runtime bundles for interoperability.

This inventory is compiled strictly from existing source comments and `recorded-from.json` files in this repository. No proprietary TikTok or ByteDance binaries, `.dll`, `.node`, `.asar`, `.pak`, or bundle files are distributed in this repository.

## Source & Protocol Provenance Table

| Path | Function / Symbol / Section | Source Referenced in Comments | Category |
| --- | --- | --- | --- |
| `bridge/app/runtime/browser_source.js` | `createBrowserVisualLayer` | TikTok LIVE Studio 1.41.2 `main-bundle.js` (`startCaptureBrowserWindow`), `8504.a255e9e0.js` (`BrowserVisual`) | MediaSDK |
| `bridge/app/runtime/visual_sources.js` | `checkBonjour`, `createMobileCast` | TikTok LIVE Studio 1.41.2 `main-bundle.js` (`IsInstallBonjour`), `50362.1e1a3cba.js` (`BytelinkVisual`), `56434.c0ab02d1.js` (phone receiver names) | MediaSDK |
| `bridge/app/bridge.js` | `WIN32_METASEC_LICENSE` | `resources/app/electron/main-bundle.js` (win32 license) | Konstanta |
| `bridge/app/bridge.js` | `QR_ASSURANCE_DOMAINS` | `main.041f3e00.js` (`_loginAssuranceDomain M`) & `main-bundle.js` (pse cookie domains) | Konstanta |
| `bridge/app/bridge.js` | Linear peak -> OBS dB meter conversion | `main-bundle.js` (`SI()`) | Port logika |
| `bridge/app/bridge.js` | Pre-login `store-idc` cookie stripping on `get_qrcode` | `main-bundle.js` (`LWo` rule) | Port logika |
| `bridge/app/bridge.js` | `syncSessionCookiesAcrossDomains` & `sessionid` synthesis from `sessionid_ss` | `main-bundle.js` (`CD` / `syncSessionInfo`) | Port logika |
| `bridge/app/bridge.js` | `ttFetchWithMeta` / `ttFetchJson` request pipeline | `main-bundle.js` (`NX` + `Vvr` + `jvr` + `uEe`) | Port logika |
| `bridge/app/bridge.js` | `liveIm` (Live Webcast IM Feed Manager) | `static/js/async/97291.67755e8f.js` | Port logika / Format protokol |
| `bridge/app/protocol/boost_feed.js`, `runtime/live_im.js`, `app/host_notices.rs` | Host notices, perception dialogs, credit mute retractions and toast timing | `97933.e38cb75f.js`, `17507.154fdf0e.js`, `40693.87793bf9.js` (IM types); `8504.a255e9e0.js`, `23565.46fad8ad.js` (modules 400231, 215106), `previewNew.7db1b8d4.js` (592493), `vendor.creator-ui.79e7fad2.js` (489235) | Port logika / Format protokol |
| `bridge/app/rpc/auth.js` | `auth.checkQrConnect` (3 regional Passport cluster polling) | `main.041f3e00.js` (`checkQRCodeStateAcrossDomains`) | Port logika |
| `bridge/app/rpc/boost.js` | `webcast.getBoostCards` | `modal.00e4f184.js` & `28455.ec179f97.js` | Port logika / Format protokol |
| `bridge/app/rpc/boost.js` | `webcast.consumeBoostCard` | `modal.00e4f184.js` | Port logika / Format protokol |
| `bridge/app/rpc/boost.js` | `webcast.ackBoostCard` | `28455.ec179f97.js` (module `615041`) | Port logika / Format protokol |
| `bridge/app/rpc/boost.js` | `webcast.getBoostedUsers` | `28455.ec179f97.js` (module `852927`) | Port logika / Format protokol |
| `bridge/app/rpc/feed.js` | `im.sendChat` (`/webcast/room/chat/`) | `static/js/36399.62a12b47.js` | Port logika / Format protokol |
| `bridge/app/rpc/scene.js` | `CANVAS_FILTER_TRANSITION` attachment | `8504.a255e9e0.js` | Format protokol |
| `bridge/app/protocol/scene_visual.js` | `layoutCanvasId` selects the vertical slot for portrait scenes, excluding the unused zero ID | `8504.a255e9e0.js` (`fo`, `fn`) | Port logika |
| `bridge/app/rpc/scene.js` | Primary microphone Lyrax AEC/ANS selection | `uot` (`Lve`) & `Ove` (TikTok LIVE Studio 1.41.2) | Port logika |
| `bridge/app/rpc/stream.js` | `webcast.getGameTags` (`/webcast/room/hashtag/list/`) | `static/js/async/30186.09d686bd.js` (module `763030` `nv()`) | Port logika / Format protokol |
| `bridge/app/rpc/stream.js` | `webcast.createRoom` (`/webcast/room/create/`) | `30186.09d686bd.js` (`getCreateRoomParams` `H`) & `8504.a255e9e0.js` (`sr()`) | Port logika / Format protokol |
| `bridge/app/protocol_core.js` | Encoder configuration table (`H264_QSV_EX` disable rule, `resolveAudioEncoder`, `resolveVideoEncoder`) | `resources/app/electron/main-bundle.js` (`s8i.default_encoder_configs` + `rule_based_encoder_configs`) | Konstanta / Port logika |
| `bridge/app/protocol_core.js` | `filterEnumeratedAppAudios` | `main-bundle.js` (`getAllAppOutputsDevices()`) | Port logika |
| `bridge/app/protocol_core.js` | `parseGameTagsResponse` | `static/js/async/30186.09d686bd.js` (module `763030` `nv`) | Port logika / Format protokol |
| `bridge/app/protocol_core.js` | `buildCreateRoomTopicParams` | `static/js/async/30186.09d686bd.js` (`getCreateRoomParams` `H`) | Format protokol |
| `bridge/app/protocol_core.js` | Boost card tier mapping, error codes, list/consume/ack/users builders & normalizers | `static/js/modal.00e4f184.js`, `static/js/28455.ec179f97.js` (modules `615041`, `852927`), `static/js/async/8504.a255e9e0.js` (`updateBoostCards()`) | Konstanta / Port logika / Format protokol |
| `bridge/app/protocol_core.js` | `buildVisualFilterPayload` | `mediasdk_proto.json` & `31530.7cbf40ea.js` (module `872069`) | Format protokol |
| `bridge/app/protocol_core.js` | Protobuf message creation coercion (`createProtoCodec`) | `main-bundle.js` | Format protokol |
| `bridge/app/protocol_core.js` | `normalizeAecOption`, `buildAudioSettingParam`, `buildFavCreateParam`, `buildRecordStreamConfig`, `buildCanvasTransitionFilterPayload` | `static/js/17507.154fdf0e.js`, `97933.e38cb75f.js`, `40693.87793bf9.js` | Format protokol / Konstanta |
| `bridge/app/protocol_core.js` | `createWebcastImCodec`, `buildImFetchUrl`, `buildImWebSocketUrl` | `static/js/async/97291.67755e8f.js` + `async/8504.a255e9e0.js` | Format protokol |
| `bridge/app/protocol_core.js` | `buildRoomChatPayload` (`/webcast/room/chat/`) | `static/js/36399.62a12b47.js` | Format protokol |
| `reference-js/src/auto_adapt.js` | `computeClientTimeDiffMs`, `evaluateAutoAdaptJson` | TikTok LIVE Studio 1.41.2 (`8504.a255e9e0.js` `diagnosis_config_v2` & Starship auto-adapt) | Port logika / Konstanta |
| `reference-js/rust/auto-adapt-rs/src/port.rs` | `compute_client_time_diff_ms`, `evaluate_auto_adapt_json` | Rust port of `reference-js/src/auto_adapt.js` (provenance: `8504.a255e9e0.js` `diagnosis_config_v2` & Starship auto-adapt) | Port logika |
| `reference-js/rust/auto-adapt-rs/recorded-from.json` | Recorded differential test cases metadata (`659` cases, `cases_hash: 0b4d6eedc718f3b3`) | Recorded from `reference-js/src/auto_adapt.js` | Nilai yang direkam |
| `reference-js/src/bandwidth_probe.js` | `classifyBandwidthLevel`, `computeDualReservationFactor`, `recommendStreamProfileJson` | TikTok LIVE Studio 1.41.2 (`8504.a255e9e0.js` `speedtest_bandwidth_level` & reservation) | Port logika / Konstanta |
| `reference-js/rust/bandwidth-probe-rs/src/port.rs` | `classify_bandwidth_level`, `compute_dual_reservation_factor`, `recommend_stream_profile_json` | Rust port of `reference-js/src/bandwidth_probe.js` (provenance: `8504.a255e9e0.js` `speedtest_bandwidth_level` & reservation) | Port logika |
| `reference-js/rust/bandwidth-probe-rs/recorded-from.json` | Recorded differential test cases metadata (`144` cases, `cases_hash: cc7b2bc03fc31329`) | Recorded from `reference-js/src/bandwidth_probe.js` | Nilai yang direkam |
| `reference-js/src/ingest_selector.js` | `buildHttpDnsRequestJson`, `classifyPushUrlJson`, `buildSeiPayloadJson`, `buildStartStreamConfigJson` | TikTok LIVE Studio 1.41.2 (`main-bundle.js` `ls_rtmp.STREAM_TYPE`, `ls_rtmp.ABRSTRATEGY_TYPE` & `8504.a255e9e0.js` `oe`/`oi`/`s_`) | Port logika / Format protokol / Konstanta |
| `reference-js/rust/ingest-selector-rs/src/port.rs` | `build_http_dns_request_json`, `classify_push_url_json`, `build_sei_payload_json`, `build_start_stream_config_json` | Rust port of `reference-js/src/ingest_selector.js` (provenance: `main-bundle.js` `ls_rtmp` & `8504.a255e9e0.js` `oe`/`oi`/`s_`) | Port logika / Format protokol |
| `reference-js/rust/ingest-selector-rs/recorded-from.json` | Recorded differential test cases metadata (`1142` cases, `cases_hash: 5ea237a7966fa062`) | Recorded from `reference-js/src/ingest_selector.js` | Nilai yang direkam |
| `scripts/extract_mediasdk_proto.js` | MediaSDK protobuf descriptor extractor | Reads user's local `resources/app/electron/main-bundle.js` at setup time to emit local `mediasdk_proto.json` (not committed) | Format protokol |

## OBS frontend and virtual camera interoperability

Reference revision [obs-rust/obs-studio 0fa1cc8b29](https://github.com/obs-rust/obs-studio/tree/0fa1cc8b297b14c592fd301fd5258894c89a6c67).

- TikTok Rust Lite's Rust source picker adapts the name suffix, independent duplication and visibility behavior of [OBSBasicSourceSelect](https://github.com/obs-rust/obs-studio/blob/0fa1cc8b297b14c592fd301fd5258894c89a6c67/frontend/dialogs/OBSBasicSourceSelect.cpp.hpp). Copyright (C) 2023 Lain Bailey and (C) 2025 Taylor Giampaolo. GPL-2.0-or-later.
- The Properties snapshot and restore behavior follows [OBSBasicProperties](https://github.com/obs-rust/obs-studio/blob/0fa1cc8b297b14c592fd301fd5258894c89a6c67/frontend/dialogs/OBSBasicProperties.cpp.hpp). Copyright (C) 2023 Lain Bailey. GPL-2.0-or-later. The frontend uses egui and TikTok Rust Lite layers instead of linking Qt or libobs.
- The Windows producer implements the [shared video queue format](https://github.com/obs-rust/obs-studio/blob/0fa1cc8b297b14c592fd301fd5258894c89a6c67/shared/obs-shared-memory-queue/shared-memory-queue.c.h) and [NV12 output convention](https://github.com/obs-rust/obs-studio/blob/0fa1cc8b297b14c592fd301fd5258894c89a6c67/plugins/win-dshow/virtualcam.c.h). No OBS driver or executable is bundled.
