#!/usr/bin/env python3
"""LoreForge Granite Docling V2 MLX worker (one-shot CLI + idle-unloading HTTP server).

Converts PDF pages or images into DocLang markup on Apple Silicon via mlx-vlm,
using Granite Docling V2's built-in density router (64 vs 256 vision tokens/tile).
"""

from __future__ import annotations

import argparse
import http.server
import io
import json
import os
import sys
import tempfile
import threading
import time
from pathlib import Path
from typing import Any


def render_pdf_pages(pdf_path: str, pages: list[int] | None, dpi: int = 144) -> list[tuple[int, str]]:
    """Render requested 1-based PDF pages to temporary PNG files at `dpi`."""
    import pypdfium2 as pdfium

    doc = pdfium.PdfDocument(pdf_path)
    total = len(doc)
    if pages:
        want = [p for p in pages if 1 <= p <= total]
    else:
        want = list(range(1, total + 1))

    scale = dpi / 72.0
    out: list[tuple[int, str]] = []
    tmp_dir = tempfile.mkdtemp(prefix="lore-docling-")
    for pno in want:
        page = doc[pno - 1]
        bitmap = page.render(scale=scale)
        img = bitmap.to_pil()
        png_path = os.path.join(tmp_dir, f"page-{pno:04d}.png")
        img.save(png_path, format="PNG")
        out.append((pno, png_path))
    doc.close()
    return out


class DoclingEngine:
    def __init__(self, model_path: str):
        self.model_path = model_path
        self._lock = threading.Lock()
        self.model: Any = None
        self.processor: Any = None

    def ensure_loaded(self) -> None:
        if self.model is not None:
            return
        from mlx_vlm import load

        self.model, self.processor = load(self.model_path)

    def convert_image(
        self,
        image_path: str,
        prompt_tag: str = "<doclang>",
        max_tokens: int = 8192,
        fine_route: bool | None = None,
    ) -> dict[str, Any]:
        with self._lock:
            self.ensure_loaded()
            import mlx.core as mx
            from PIL import Image
            from mlx_vlm import generate
            from mlx_vlm.prompt_utils import apply_chat_template

            t0 = time.perf_counter()
            img = Image.open(image_path).convert("RGB")
            if fine_route is None and hasattr(self.model, "predict_fine_route"):
                try:
                    tiles = self.processor.image_processor(img, return_tensors="np")
                    fine_route = bool(
                        self.model.predict_fine_route(
                            mx.array(tiles["pixel_values"]),
                            mx.array(tiles["pixel_attention_mask"]),
                        ).item()
                    )
                except ValueError:
                    # Docling V2 2B has no density router (only 500M does).
                    fine_route = None
            prompt = apply_chat_template(
                self.processor, self.model.config, prompt_tag, num_images=1
            )
            kwargs: dict[str, Any] = {
                "image": [image_path],
                "max_tokens": max_tokens,
                "temperature": 0.0,
            }
            if fine_route is not None:
                kwargs["fine_route"] = fine_route
            result = generate(self.model, self.processor, prompt, **kwargs)
            elapsed_ms = int((time.perf_counter() - t0) * 1000)
            text = result.text if hasattr(result, "text") else str(result)
            return {
                "doclang": text,
                "fine_route": fine_route,
                "elapsed_ms": elapsed_ms,
            }

    def convert_file(
        self,
        path: str,
        pages: list[int] | None = None,
        first_pages: int | None = None,
        prompt_tag: str = "<doclang>",
        max_tokens: int = 8192,
        dpi: int = 144,
        fine_route: bool | None = None,
    ) -> dict[str, Any]:
        p = Path(path)
        if not p.is_file():
            raise FileNotFoundError(f"file not found: {path}")

        ext = p.suffix.lower()
        t0 = time.perf_counter()
        results: list[dict[str, Any]] = []

        if ext == ".pdf":
            req_pages = pages
            if req_pages is None and first_pages is not None and first_pages > 0:
                req_pages = list(range(1, first_pages + 1))
            rendered = render_pdf_pages(str(p), req_pages, dpi=dpi)
            tmp_dir = os.path.dirname(rendered[0][1]) if rendered else None
            try:
                for pno, png_path in rendered:
                    r = self.convert_image(
                        png_path,
                        prompt_tag=prompt_tag,
                        max_tokens=max_tokens,
                        fine_route=fine_route,
                    )
                    r["page"] = pno
                    results.append(r)
            finally:
                if tmp_dir:
                    import shutil

                    shutil.rmtree(tmp_dir, ignore_errors=True)
        else:
            r = self.convert_image(
                str(p),
                prompt_tag=prompt_tag,
                max_tokens=max_tokens,
                fine_route=fine_route,
            )
            r["page"] = 1
            results.append(r)

        return {
            "model": self.model_path,
            "file": str(p),
            "pages": results,
            "total_ms": int((time.perf_counter() - t0) * 1000),
        }


def run_server(model_path: str, port: int, idle_secs: int) -> None:
    engine = DoclingEngine(model_path)
    last_activity = [time.monotonic()]
    shutdown_flag = threading.Event()

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: Any) -> None:
            pass

        def _send(self, status: int, body: dict[str, Any]) -> None:
            raw = json.dumps(body, ensure_ascii=False).encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def do_GET(self) -> None:
            last_activity[0] = time.monotonic()
            if self.path == "/health":
                self._send(200, {"ok": True, "model": model_path, "loaded": engine.model is not None})
            else:
                self._send(404, {"error": "not found"})

        def do_POST(self) -> None:
            last_activity[0] = time.monotonic()
            length = int(self.headers.get("Content-Length", "0"))
            raw = self.rfile.read(length) if length > 0 else b"{}"
            try:
                payload = json.loads(raw.decode("utf-8"))
            except Exception as exc:
                self._send(400, {"error": f"invalid json: {exc}"})
                return

            if self.path == "/shutdown":
                self._send(200, {"ok": True})
                shutdown_flag.set()
                return

            if self.path == "/convert":
                try:
                    res = engine.convert_file(
                        path=payload["path"],
                        pages=payload.get("pages"),
                        first_pages=payload.get("first_pages"),
                        prompt_tag=payload.get("prompt_tag", "<doclang>"),
                        max_tokens=int(payload.get("max_tokens", 8192)),
                        dpi=int(payload.get("dpi", 144)),
                        fine_route=payload.get("fine_route"),
                    )
                    last_activity[0] = time.monotonic()
                    self._send(200, res)
                except Exception as exc:
                    self._send(500, {"error": str(exc)})
                return

            self._send(404, {"error": "not found"})

    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
    actual_port = server.server_address[1]
    print(json.dumps({"ready": True, "port": actual_port, "model": model_path}), flush=True)

    def watchdog() -> None:
        while not shutdown_flag.is_set():
            time.sleep(5)
            if idle_secs > 0 and (time.monotonic() - last_activity[0]) >= idle_secs:
                shutdown_flag.set()
                break
        server.shutdown()

    threading.Thread(target=watchdog, daemon=True).start()
    try:
        server.serve_forever()
    finally:
        server.server_close()


def main() -> None:
    parser = argparse.ArgumentParser(description="LoreForge Granite Docling V2 MLX worker")
    parser.add_argument("--model", required=True, help="Local directory or HF model id")
    parser.add_argument("--serve", action="store_true", help="Run idle-unloading HTTP server")
    parser.add_argument("--port", type=int, default=0, help="Port for --serve (0 = ephemeral)")
    parser.add_argument("--idle-secs", type=int, default=180, help="Idle seconds before exit")
    parser.add_argument("--file", help="One-shot input PDF or image path")
    parser.add_argument("--pages", help="Comma-separated 1-based page numbers")
    parser.add_argument("--first-pages", type=int, help="Only parse first N pages of PDF")
    parser.add_argument("--prompt-tag", default="<doclang>", help="DocLang prompt tag")
    parser.add_argument("--max-tokens", type=int, default=8192)
    parser.add_argument("--dpi", type=int, default=144)
    args = parser.parse_args()

    if args.serve:
        run_server(args.model, args.port, args.idle_secs)
        return

    if not args.file:
        print(json.dumps({"error": "--file or --serve is required"}), file=sys.stderr)
        sys.exit(2)

    pages = [int(x) for x in args.pages.split(",") if x.strip()] if args.pages else None
    engine = DoclingEngine(args.model)
    res = engine.convert_file(
        path=args.file,
        pages=pages,
        first_pages=args.first_pages,
        prompt_tag=args.prompt_tag,
        max_tokens=args.max_tokens,
        dpi=args.dpi,
    )
    print(json.dumps(res, ensure_ascii=False))


if __name__ == "__main__":
    main()
