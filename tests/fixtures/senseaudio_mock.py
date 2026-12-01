#!/usr/bin/env python3
"""Minimal in-process Speech Provider contract mock.

The mock deliberately records only request shapes, safe numeric metadata, and
hashes. It never writes request text, authorization values, or response audio
hex to disk.

`--provider` selects which provider contract the mock enforces. The default
(`senseaudio`) keeps the historical behaviour byte-for-byte so the existing
SenseAudio contract script never needs to change; `minimax` enforces the
MiniMax model name, its real voice IDs and the identical top-level request key
set (MiniMax rejects `emotion`/`style` in the synchronous `t2a_v2` contract we
use, so a request that grows one of them must be rejected here).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any


VOICE_IDS = {
    "male_0004_a",
    "male_0028_a",
    "female_0033_b",
    "female_0038_b",
}
RAW_BREAK_CONTROL = re.compile(r"<break(?:\s|>)", re.IGNORECASE)


class ProviderContract:
    """One provider's request contract: the model and the voice IDs it accepts."""

    def __init__(self, name: str, model: str, voices: dict[str, dict[str, Any]]) -> None:
        self.name = name
        self.model = model
        self.voices = voices

    def voice_ids(self) -> list[str]:
        return sorted(self.voices)

    def system_voice_entries(self) -> list[dict[str, Any]]:
        return [dict(entry, voice_id=voice_id) for voice_id, entry in sorted(self.voices.items())]


# SenseAudio 的音色：只有 `voice_id`，其余字段供应商不返回。
SENSEAUDIO_CONTRACT = ProviderContract(
    name="senseaudio",
    model="sensenova-tts-2.0",
    voices={voice_id: {} for voice_id in VOICE_IDS},
)

# MiniMax 的音色用官方命名空间（`male-qn-qingse` 或
# `Chinese (Mandarin)_Lyrical_Voice` 这类含空格的展示 ID），并且目录带展示名。
MINIMAX_CONTRACT = ProviderContract(
    name="minimax",
    model="speech-2.8-hd",
    voices={
        "male-qn-qingse": {"voice_name": "青涩青年男声", "description": ["男声", "中文"]},
        "female-shaonv": {"voice_name": "少女音", "description": ["女声", "中文"]},
        "Chinese (Mandarin)_Lyrical_Voice": {
            "voice_name": "Chinese (Mandarin) Lyrical Voice",
            "description": ["中文", "抒情"],
        },
    },
)

PROVIDER_CONTRACTS = {
    SENSEAUDIO_CONTRACT.name: SENSEAUDIO_CONTRACT,
    MINIMAX_CONTRACT.name: MINIMAX_CONTRACT,
}

# 合成请求的顶层键集合：两家供应商共用同一份契约。
TTS_REQUEST_KEYS = ["audio_setting", "model", "stream", "text", "voice_setting"]
# 首版固定音频规格，两家供应商一致。
AUDIO_SETTING = {"bitrate": 128000, "channel": 2, "format": "mp3", "sample_rate": 32000}


class MockState:
    def __init__(
        self,
        audio_path: Path,
        expected_key: str,
        summary_path: Path,
        contract: ProviderContract,
        tts_base_resp_status_code: int,
        catalog_base_resp_status_code: int = 0,
    ) -> None:
        self.audio_bytes = audio_path.read_bytes()
        self.expected_key = expected_key
        self.summary_path = summary_path
        self.contract = contract
        # MiniMax 把鉴权/限流/额度耗尽都放在 HTTP 200 的 `base_resp` 里，不显式注入
        # 就无法覆盖这些映射。两个 endpoint 分开注入，是为了让「额度耗尽」既可以落在
        # 计费的合成请求上，也可以落在更早的免费目录请求上——两条路径的错误码不同。
        self.tts_base_resp_status_code = tts_base_resp_status_code
        self.catalog_base_resp_status_code = catalog_base_resp_status_code
        self.voice_requests: list[dict[str, Any]] = []
        self.tts_requests: list[dict[str, Any]] = []
        self.lock = threading.Lock()

    def write_summary(self) -> None:
        summary = {
            "voice_requests": self.voice_requests,
            "tts_requests": self.tts_requests,
        }
        temporary = self.summary_path.with_name(self.summary_path.name + ".tmp")
        temporary.write_text(
            json.dumps(summary, ensure_ascii=False, sort_keys=True), encoding="utf-8"
        )
        temporary.replace(self.summary_path)

    def append_voice_request(self, record: dict[str, Any]) -> None:
        with self.lock:
            self.voice_requests.append(record)
            self.write_summary()

    def append_tts_request(self, record: dict[str, Any]) -> None:
        with self.lock:
            self.tts_requests.append(record)
            self.write_summary()


class SenseAudioMockHandler(BaseHTTPRequestHandler):
    state: MockState

    def log_message(self, _format: str, *_args: Any) -> None:
        return

    def _request_json(self) -> dict[str, Any]:
        try:
            content_length = int(self.headers.get("Content-Length", "0"))
            body = self.rfile.read(content_length)
            value = json.loads(body)
        except (ValueError, json.JSONDecodeError):
            return {}
        return value if isinstance(value, dict) else {}

    def _authorized(self) -> bool:
        expected = f"Bearer {self.state.expected_key}"
        return self.headers.get("Authorization") == expected

    def _send_json(self, status: int, payload: dict[str, Any]) -> None:
        encoded = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode(
            "utf-8"
        )
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(encoded)))
        self.end_headers()
        self.wfile.write(encoded)

    def do_POST(self) -> None:  # noqa: N802 - stdlib handler API
        payload = self._request_json()
        authorized = self._authorized()

        if self.path == "/v1/get_voice":
            if not authorized:
                status = 401
                response: dict[str, Any] = {
                    "code": "unauthorized",
                    "message": "mock authorization failed",
                }
            elif payload == {"voice_type": "all"}:
                status = 200
                if self.state.catalog_base_resp_status_code != 0:
                    response = {
                        "base_resp": {
                            "status_code": self.state.catalog_base_resp_status_code,
                            "status_msg": "mock injected business failure",
                        }
                    }
                else:
                    response = {
                        "system_voice": self.state.contract.system_voice_entries(),
                        "voice_cloning": [],
                        "voice_generation": [],
                        "base_resp": {"status_code": 0, "status_msg": "success"},
                    }
            elif payload == {}:
                status = 400
                response = {
                    "code": "voice_type_required",
                    "message": "mock requires voice_type",
                }
            else:
                status = 400
                response = {"code": "invalid_request", "message": "mock request shape"}

            self.state.append_voice_request(
                {
                    "body_shape": (
                        "voice_type_all"
                        if payload == {"voice_type": "all"}
                        else "empty_object"
                        if payload == {}
                        else "other"
                    ),
                    "voice_type": payload.get("voice_type"),
                    "authorization_valid": authorized,
                    "http_status": status,
                }
            )
            self._send_json(status, response)
            return

        if self.path == "/v1/t2a_v2":
            voice_setting = payload.get("voice_setting")
            audio_setting = payload.get("audio_setting")
            text = payload.get("text")
            text_value = text if isinstance(text, str) else ""
            voice_values = voice_setting if isinstance(voice_setting, dict) else {}
            audio_values = audio_setting if isinstance(audio_setting, dict) else {}
            record = {
                "provider": self.state.contract.name,
                "request_keys": sorted(payload.keys()),
                "authorization_valid": authorized,
                "stream": payload.get("stream"),
                "model": payload.get("model"),
                "voice_id": voice_values.get("voice_id"),
                "speed": voice_values.get("speed"),
                "volume": voice_values.get("vol"),
                "pitch": voice_values.get("pitch"),
                "audio_format": audio_values.get("format"),
                "sample_rate": audio_values.get("sample_rate"),
                "bitrate": audio_values.get("bitrate"),
                "channel": audio_values.get("channel"),
                "text_length": len(text_value),
                "text_sha256": hashlib.sha256(text_value.encode("utf-8")).hexdigest(),
                "raw_break_control": bool(RAW_BREAK_CONTROL.search(text_value)),
                "zero_width_guard": "<\u200bbreak" in text_value,
                "has_product_control_fields": any(
                    key in payload or key in voice_values for key in ("emotion", "style")
                ),
            }
            self.state.append_tts_request(record)

            if not authorized:
                self._send_json(
                    401,
                    {"code": "unauthorized", "message": "mock authorization failed"},
                )
                return
            if (
                sorted(payload.keys()) != TTS_REQUEST_KEYS
                or payload.get("model") != self.state.contract.model
                or payload.get("stream") is not False
                or voice_values.get("voice_id") not in self.state.contract.voices
                or audio_values != AUDIO_SETTING
            ):
                self._send_json(
                    400,
                    {"code": "invalid_request", "message": "mock request contract"},
                )
                return

            # 额度耗尽等业务失败发生在 HTTP 200 上：两家供应商都把状态放在 base_resp，
            # 响应里没有 data.audio。
            if self.state.tts_base_resp_status_code != 0:
                self._send_json(
                    200,
                    {
                        "base_resp": {
                            "status_code": self.state.tts_base_resp_status_code,
                            "status_msg": "mock injected business failure",
                        }
                    },
                )
                return

            # The hex representation exists only in this response buffer. It
            # is never written to the request summary or an artifact file.
            self._send_json(
                200,
                {
                    "data": {"audio": self.state.audio_bytes.hex(), "status": 2},
                    "extra_info": {
                        "audio_length": 250,
                        "audio_sample_rate": 32000,
                        "audio_size": len(self.state.audio_bytes),
                        "bitrate": 128000,
                        "audio_format": "mp3",
                        "audio_channel": 2,
                        "usage_characters": len(text_value),
                    },
                    "trace_id": "mock-trace-001",
                    "base_resp": {"status_code": 0, "status_msg": "success"},
                },
            )
            return

        self._send_json(404, {"code": "not_found", "message": "mock path"})


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    parser.add_argument("--port-file", type=Path, required=True)
    parser.add_argument("--summary-file", type=Path, required=True)
    parser.add_argument("--audio-file", type=Path, required=True)
    parser.add_argument("--expected-key", required=True)
    # 缺省保持 SenseAudio 契约，senseaudio_contract.sh 无需改动。
    parser.add_argument(
        "--provider",
        choices=sorted(PROVIDER_CONTRACTS),
        default=SENSEAUDIO_CONTRACT.name,
    )
    parser.add_argument(
        "--tts-base-resp-status-code",
        type=int,
        default=0,
        help="合成 endpoint 的 base_resp.status_code；非 0 时返回业务失败（无音频）",
    )
    parser.add_argument(
        "--catalog-base-resp-status-code",
        type=int,
        default=0,
        help="音色目录 endpoint 的 base_resp.status_code；非 0 时返回业务失败（无目录）",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    args.port_file.parent.mkdir(parents=True, exist_ok=True)
    args.summary_file.parent.mkdir(parents=True, exist_ok=True)
    state = MockState(
        args.audio_file,
        args.expected_key,
        args.summary_file,
        PROVIDER_CONTRACTS[args.provider],
        args.tts_base_resp_status_code,
        args.catalog_base_resp_status_code,
    )
    state.write_summary()

    class Server(ThreadingHTTPServer):
        allow_reuse_address = True

    server = Server(("127.0.0.1", 0), SenseAudioMockHandler)
    SenseAudioMockHandler.state = state
    args.port_file.write_text(str(server.server_port), encoding="ascii")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
