#!/usr/bin/env python3
"""Minimal Fish Audio contract mock.

Separate from `senseaudio_mock.py` on purpose: Fish Audio differs from both other
channels in ways that mock is built around — the catalog is a **GET** on `/model`,
the model name travels in an HTTP **header**, and a successful synthesis response
is **raw audio bytes** rather than a JSON envelope with hex audio. Bending the
existing mock into that shape would have made its SenseAudio/MiniMax branches
conditional on the same axis as the response encoding.

The mock records request shapes, safe numeric metadata and hashes only. It never
writes request text, authorization values or audio bytes to disk.

`--tts-status` injects the HTTP status the synthesis endpoint answers with, so the
402 (no credit) / 429 / 503 mappings can be exercised without a real account.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any
from urllib.parse import parse_qs, urlparse


# 自己的音色（`self=true`）：默认音色 + 一个普通克隆音色 + 一个训练中的模型。
OWN_VOICES = [
    {
        "_id": "9a9cf47702da476aa4629e2506d4a857",
        "type": "tts",
        "title": "Energetic Male",
        "state": "trained",
        "tags": ["male", "en"],
        "created_at": "2026-01-02T03:04:05Z",
    },
    {
        "_id": "fish-own-voice-b",
        "type": "tts",
        "title": "旁白男声",
        "state": "trained",
        "tags": ["narration", "zh"],
        "created_at": "2026-02-03T04:05:06Z",
    },
    {
        "_id": "fish-training-voice",
        "type": "tts",
        "title": "还在训练",
        "state": "training",
        "tags": [],
        "created_at": "2026-02-04T04:05:06Z",
    },
]

# 公共音色库（不带 `self`）：新账号自己的目录为空，靠这一段才有可选音色。
PUBLIC_VOICES = [
    {
        "_id": "fish-public-voice-1",
        "type": "tts",
        "title": "Public Narrator",
        "state": "trained",
        "tags": ["public"],
        "created_at": "2026-01-05T00:00:00Z",
    },
    {
        "_id": "fish-public-voice-2",
        "type": "tts",
        "title": "Public Storyteller",
        "state": "trained",
        "tags": ["public"],
        "created_at": "2026-01-06T00:00:00Z",
    },
]

# 公共音色库的「第 101 条」：能按 ID 查到，但不在目录第一页里。
# 这正是自定义音色要解决的场景：平台上的条目远多于目录能拉回来的那一页。
LOOKUP_ONLY_VOICES = [
    {
        "_id": "fish-library-extra",
        "type": "tts",
        "title": "Library Extra Voice",
        "state": "trained",
        "tags": ["public"],
        "created_at": "2026-01-07T00:00:00Z",
    },
    {
        "_id": "fish-lookup-training",
        "type": "tts",
        "title": "Lookup Training Voice",
        "state": "training",
        "tags": [],
        "created_at": "2026-01-08T00:00:00Z",
    },
]

USABLE_VOICE_IDS = {
    voice["_id"]
    for voice in OWN_VOICES + PUBLIC_VOICES + LOOKUP_ONLY_VOICES
    if voice["state"] == "trained"
}

# 合成请求体的顶层键集合。Fish Audio 的 `model` 在头里，不在体里；`pitch` 根本不存在。
TTS_BODY_KEYS = [
    "format",
    "mp3_bitrate",
    "normalize",
    "prosody",
    "reference_id",
    "sample_rate",
    "text",
]
PROSODY_KEYS = ["speed", "volume"]


class MockState:
    def __init__(
        self,
        audio_path: Path,
        expected_key: str,
        summary_path: Path,
        model: str,
        tts_status: int,
    ) -> None:
        self.audio_bytes = audio_path.read_bytes()
        self.expected_key = expected_key
        self.summary_path = summary_path
        self.model = model
        self.tts_status = tts_status
        self.catalog_requests: list[dict[str, Any]] = []
        self.voice_lookup_requests: list[dict[str, Any]] = []
        self.tts_requests: list[dict[str, Any]] = []
        self.lock = threading.Lock()

    def write_summary(self) -> None:
        summary = {
            "catalog_requests": self.catalog_requests,
            "voice_lookup_requests": self.voice_lookup_requests,
            "tts_requests": self.tts_requests,
        }
        temporary = self.summary_path.with_name(self.summary_path.name + ".tmp")
        temporary.write_text(
            json.dumps(summary, ensure_ascii=False, sort_keys=True), encoding="utf-8"
        )
        temporary.replace(self.summary_path)

    def append_voice_lookup_request(self, record: dict[str, Any]) -> None:
        with self.lock:
            self.voice_lookup_requests.append(record)
            self.write_summary()

    def append_catalog_request(self, record: dict[str, Any]) -> None:
        with self.lock:
            self.catalog_requests.append(record)
            self.write_summary()

    def append_tts_request(self, record: dict[str, Any]) -> None:
        with self.lock:
            self.tts_requests.append(record)
            self.write_summary()


class FishAudioMockHandler(BaseHTTPRequestHandler):
    state: MockState

    def log_message(self, _format: str, *_args: Any) -> None:
        return

    def _authorized(self) -> bool:
        return self.headers.get("Authorization") == f"Bearer {self.state.expected_key}"

    def _send_json(self, status: int, payload: dict[str, Any]) -> None:
        encoded = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode(
            "utf-8"
        )
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(encoded)))
        self.end_headers()
        self.wfile.write(encoded)

    def _send_audio(self) -> None:
        self.send_response(200)
        self.send_header("Content-Type", "audio/mpeg")
        self.send_header("Content-Length", str(len(self.state.audio_bytes)))
        self.end_headers()
        self.wfile.write(self.state.audio_bytes)

    def do_GET(self) -> None:  # noqa: N802 - stdlib handler API
        parsed = urlparse(self.path)
        if parsed.path.startswith("/model/"):
            self._serve_voice_lookup(parsed.path[len("/model/") :])
            return
        if parsed.path != "/model":
            self._send_json(404, {"status": 404, "message": "mock path"})
            return

        query = parse_qs(parsed.query)
        own_only = query.get("self", ["false"])[0].lower() == "true"
        authorized = self._authorized()
        items = OWN_VOICES if own_only else PUBLIC_VOICES
        status = 200 if authorized else 401

        self.state.append_catalog_request(
            {
                "authorization_valid": authorized,
                "self": own_only,
                "page_number": query.get("page_number", [None])[0],
                "page_size": query.get("page_size", [None])[0],
                "http_status": status,
            }
        )
        if not authorized:
            self._send_json(401, {"status": 401, "message": "mock authorization failed"})
            return

        self._send_json(
            status,
            {"total": len(items), "items": items, "has_more": False},
        )

    def _serve_voice_lookup(self, voice_id: str) -> None:
        """`GET /model/{id}`：自定义音色加入前的单条核实。"""
        authorized = self._authorized()
        model = next(
            (
                entry
                for entry in OWN_VOICES + PUBLIC_VOICES + LOOKUP_ONLY_VOICES
                if entry["_id"] == voice_id
            ),
            None,
        )
        if not authorized:
            status = 401
        elif model is None:
            status = 404
        else:
            status = 200

        self.state.append_voice_lookup_request(
            {
                "voice_id": voice_id,
                "authorization_valid": authorized,
                "http_status": status,
            }
        )
        if status == 401:
            self._send_json(401, {"status": 401, "message": "mock authorization failed"})
            return
        if status == 404 or model is None:
            self._send_json(404, {"status": 404, "message": "mock voice not found"})
            return
        self._send_json(200, model)

    def do_POST(self) -> None:  # noqa: N802 - stdlib handler API
        if self.path != "/v1/tts":
            self._send_json(404, {"status": 404, "message": "mock path"})
            return

        try:
            content_length = int(self.headers.get("Content-Length", "0"))
            payload = json.loads(self.rfile.read(content_length))
        except (ValueError, json.JSONDecodeError):
            payload = {}
        if not isinstance(payload, dict):
            payload = {}

        text = payload.get("text")
        text_value = text if isinstance(text, str) else ""
        prosody = payload.get("prosody")
        prosody_values = prosody if isinstance(prosody, dict) else {}
        authorized = self._authorized()

        self.state.append_tts_request(
            {
                "model_header": self.headers.get("model"),
                "authorization_valid": authorized,
                "body_keys": sorted(payload.keys()),
                "prosody_keys": sorted(prosody_values.keys()),
                "reference_id": payload.get("reference_id"),
                "format": payload.get("format"),
                "sample_rate": payload.get("sample_rate"),
                "mp3_bitrate": payload.get("mp3_bitrate"),
                "speed": prosody_values.get("speed"),
                "volume": prosody_values.get("volume"),
                "normalize": payload.get("normalize"),
                "text_length": len(text_value),
                "text_sha256": hashlib.sha256(text_value.encode("utf-8")).hexdigest(),
                "has_pitch": "pitch" in payload or "pitch" in prosody_values,
            }
        )

        if not authorized:
            self._send_json(401, {"status": 401, "message": "mock authorization failed"})
            return
        if self.state.tts_status != 200:
            self._send_json(
                self.state.tts_status,
                {"status": self.state.tts_status, "message": "mock injected failure"},
            )
            return
        if self.headers.get("model") != self.state.model:
            self._send_json(400, {"status": 400, "message": "mock model header"})
            return
        if sorted(payload.keys()) != TTS_BODY_KEYS:
            self._send_json(400, {"status": 400, "message": "mock request keys"})
            return
        if sorted(prosody_values.keys()) != PROSODY_KEYS:
            self._send_json(400, {"status": 400, "message": "mock prosody keys"})
            return
        if payload.get("reference_id") not in USABLE_VOICE_IDS:
            self._send_json(400, {"status": 400, "message": "mock reference_id"})
            return
        if payload.get("format") != "mp3" or payload.get("normalize") is not True:
            self._send_json(400, {"status": 400, "message": "mock audio request"})
            return

        self._send_audio()


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    parser.add_argument("--port-file", type=Path, required=True)
    parser.add_argument("--summary-file", type=Path, required=True)
    parser.add_argument("--audio-file", type=Path, required=True)
    parser.add_argument("--expected-key", required=True)
    parser.add_argument("--model", default="s3-pro-free")
    parser.add_argument(
        "--tts-status",
        type=int,
        default=200,
        help="合成 endpoint 直接返回的 HTTP 状态；非 200 时返回 JSON 错误体",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    args.port_file.parent.mkdir(parents=True, exist_ok=True)

    state = MockState(
        audio_path=args.audio_file,
        expected_key=args.expected_key,
        summary_path=args.summary_file,
        model=args.model,
        tts_status=args.tts_status,
    )
    handler = type("BoundHandler", (FishAudioMockHandler,), {"state": state})
    server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
    args.port_file.write_text(str(server.server_address[1]), encoding="utf-8")
    try:
        server.serve_forever()
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
