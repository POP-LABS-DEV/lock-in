#!/usr/bin/env python3
"""Write tiny ONNX stand-ins, scene PNGs, and the preprocess reference.

The reference tensors use the catalog math (half-pixel bilinear, then rescale
and mean/std). They are not the Hugging Face processor.
"""

import hashlib
import math
import struct
from pathlib import Path

import numpy as np
from onnx import TensorProto, helper
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1] / "fixtures"
FONT = "/usr/share/fonts/TTF/DejaVuSans.ttf"
REV = 1


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    digest.update(path.read_bytes())
    return digest.hexdigest()


def model(nodes, inputs, outputs, inits=None):
    graph = helper.make_graph(nodes, "fixture", inputs, outputs, inits or [])
    built = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 11)])
    built.ir_version = 8
    return built


def const(name, shape, values):
    tensor = helper.make_tensor(name, TensorProto.FLOAT, list(shape), values)
    return helper.make_node("Constant", [], [name], value=tensor)


def consume_float(nodes, names, rank):
    sums = []
    for name in names:
        out = f"{name}_sum"
        nodes.append(helper.make_node("ReduceSum", [name], [out], axes=list(range(rank)), keepdims=0))
        sums.append(out)
    if len(sums) == 1:
        nodes.append(helper.make_node("Identity", sums, ["total"]))
    else:
        nodes.append(helper.make_node("Sum", sums, ["total"]))
    nodes.append(const("zero", [], [0.0]))
    nodes.append(helper.make_node("Mul", ["total", "zero"], ["killed"]))


def consume_int(nodes, names, rank):
    casts = []
    for name in names:
        cast = f"{name}_f"
        nodes.append(helper.make_node("Cast", [name], [cast], to=TensorProto.FLOAT))
        casts.append(cast)
    consume_float(nodes, casts, rank)


def constant_logits(path, input_name, in_shape, output_name, values, out_shape):
    nodes = []
    consume_float(nodes, [input_name], len(in_shape))
    nodes.append(const("logits_c", out_shape, values))
    nodes.append(helper.make_node("Add", ["logits_c", "killed"], [output_name]))
    info_in = helper.make_tensor_value_info(input_name, TensorProto.FLOAT, in_shape)
    info_out = helper.make_tensor_value_info(output_name, TensorProto.FLOAT, out_shape)
    path.write_bytes(model(nodes, [info_in], [info_out]).SerializeToString())


def clip_vision(path):
    nodes = [helper.make_node("ReduceMean", ["pixel_values"], ["mean"], keepdims=0)]
    nodes.append(helper.make_node("Unsqueeze", ["mean"], ["mean1"], axes=[0]))
    tail = [1.0] + [0.0] * 510
    nodes.append(const("tail", [511], tail))
    nodes.append(helper.make_node("Concat", ["mean1", "tail"], ["vec"], axis=0))
    nodes.append(helper.make_node("Unsqueeze", ["vec"], ["image_embeds"], axes=[0]))
    info_in = helper.make_tensor_value_info("pixel_values", TensorProto.FLOAT, [1, 3, 256, 256])
    info_out = helper.make_tensor_value_info("image_embeds", TensorProto.FLOAT, [1, 512])
    path.write_bytes(model(nodes, [info_in], [info_out]).SerializeToString())


def clip_text(path):
    nodes = []
    consume_int(nodes, ["input_ids"], 2)
    values = [0.0] * 512
    values[0] = 1.0
    nodes.append(const("text_c", [1, 512], values))
    nodes.append(helper.make_node("Add", ["text_c", "killed"], ["text_embeds"]))
    info_in = helper.make_tensor_value_info("input_ids", TensorProto.INT64, [1, 77])
    info_out = helper.make_tensor_value_info("text_embeds", TensorProto.FLOAT, [1, 512])
    path.write_bytes(model(nodes, [info_in], [info_out]).SerializeToString())


def minilm(path):
    nodes = []
    consume_int(nodes, ["input_ids", "attention_mask", "token_type_ids"], 2)
    hidden = [0.0] * (8 * 384)
    for step in range(8):
        hidden[step * 384] = 1.0
    nodes.append(const("hidden_c", [1, 8, 384], hidden))
    nodes.append(helper.make_node("Add", ["hidden_c", "killed"], ["last_hidden_state"]))
    inputs = [
        helper.make_tensor_value_info(name, TensorProto.INT64, [1, 8])
        for name in ("input_ids", "attention_mask", "token_type_ids")
    ]
    output = helper.make_tensor_value_info("last_hidden_state", TensorProto.FLOAT, [1, 8, 384])
    path.write_bytes(model(nodes, inputs, [output]).SerializeToString())


def det(path):
    nodes = []
    consume_float(nodes, ["x"], 4)
    values = [0.0] * (32 * 32)
    for y in range(8, 24):
        for x in range(4, 28):
            values[y * 32 + x] = 1.0
    nodes.append(const("map_c", [1, 1, 32, 32], values))
    nodes.append(helper.make_node("Add", ["map_c", "killed"], ["fetch_name_0"]))
    info_in = helper.make_tensor_value_info("x", TensorProto.FLOAT, [1, 3, 32, 32])
    info_out = helper.make_tensor_value_info("fetch_name_0", TensorProto.FLOAT, [1, 1, 32, 32])
    path.write_bytes(model(nodes, [info_in], [info_out]).SerializeToString())


def rec(path):
    nodes = []
    consume_float(nodes, ["x"], 4)
    peaks = [1, 2, 3, 4, 1]
    values = []
    for peak in peaks:
        row = [0.0] * 5
        row[peak] = 8.0
        values.extend(row)
    nodes.append(const("logits_c", [1, 5, 5], values))
    nodes.append(helper.make_node("Add", ["logits_c", "killed"], ["fetch_name_0"]))
    info_in = helper.make_tensor_value_info("x", TensorProto.FLOAT, [1, 3, 48, 160])
    info_out = helper.make_tensor_value_info("fetch_name_0", TensorProto.FLOAT, [1, 5, 5])
    path.write_bytes(model(nodes, [info_in], [info_out]).SerializeToString())


def resize(rgb, width, height, dw, dh):
    out = np.zeros((dh, dw, 3), np.uint8)
    for y in range(dh):
        sy = (y + 0.5) * height / dh - 0.5
        y0 = min(height - 1, max(0, math.floor(sy)))
        y1 = min(height - 1, y0 + 1)
        fy = max(0.0, sy - y0)
        for x in range(dw):
            sx = (x + 0.5) * width / dw - 0.5
            x0 = min(width - 1, max(0, math.floor(sx)))
            x1 = min(width - 1, x0 + 1)
            fx = max(0.0, sx - x0)
            for c in range(3):
                p00 = float(rgb[y0, x0, c])
                p01 = float(rgb[y0, x1, c])
                p10 = float(rgb[y1, x0, c])
                p11 = float(rgb[y1, x1, c])
                value = (p00 * (1 - fx) + p01 * fx) * (1 - fy) + (p10 * (1 - fx) + p11 * fx) * fy
                out[y, x, c] = int(min(255.0, max(0.0, value)))
    return out


def nchw(rgb, edge, normalize, crop):
    height, width, _ = rgb.shape
    if crop == "stretch":
        image = resize(rgb, width, height, edge, edge)
    else:
        short = min(width, height)
        scale = edge / short
        dw = max(edge, int(round(width * scale)))
        dh = max(edge, int(round(height * scale)))
        scaled = resize(rgb, width, height, dw, dh)
        x0 = (dw - edge) // 2
        y0 = (dh - edge) // 2
        image = scaled[y0 : y0 + edge, x0 : x0 + edge]
    tensor = np.zeros((1, 3, edge, edge), np.float32)
    for y in range(edge):
        for x in range(edge):
            for c in range(3):
                value = float(image[y, x, c]) / 255.0
                if normalize:
                    value = (value - 0.5) / 0.5
                tensor[0, c, y, x] = value
    return tensor


def canvas(width, height, color):
    image = Image.new("RGB", (width, height), color)
    return image


def text(draw, xy, body, size, fill):
    font = ImageFont.truetype(FONT, size)
    draw.text(xy, body, font=font, fill=fill)


def scenes(directory):
    directory.mkdir(parents=True, exist_ok=True)
    settings = canvas(320, 480, (236, 236, 236))
    draw = ImageDraw.Draw(settings)
    text(draw, (24, 30), "Settings", 36, (20, 20, 20))
    for index, label in enumerate(("Wi-Fi", "Bluetooth", "Display", "Sound", "Battery")):
        y = 110 + index * 58
        draw.rounded_rectangle((16, y, 304, y + 46), 8, fill=(255, 255, 255))
        text(draw, (32, y + 8), label, 22, (30, 30, 30))
    settings.save(directory / "settings.png")

    chat = canvas(320, 480, (230, 236, 242))
    draw = ImageDraw.Draw(chat)
    text(draw, (24, 20), "Alex", 28, (20, 20, 20))
    draw.rounded_rectangle((20, 80, 230, 150), 16, fill=(255, 255, 255))
    text(draw, (36, 100), "On my way", 22, (20, 20, 20))
    draw.rounded_rectangle((90, 180, 300, 250), 16, fill=(180, 220, 180))
    text(draw, (106, 200), "See you there", 22, (20, 20, 20))
    chat.save(directory / "chat.png")

    town = canvas(320, 480, (170, 210, 160))
    draw = ImageDraw.Draw(town)
    draw.polygon([(20, 40), (300, 80), (280, 440), (40, 420)], fill=(90, 140, 200))
    draw.rectangle((140, 160, 190, 210), fill=(220, 80, 70))
    text(draw, (120, 20), "Map", 28, (20, 40, 20))
    town.save(directory / "map.png")

    news = canvas(320, 520, (250, 248, 244))
    draw = ImageDraw.Draw(news)
    text(draw, (16, 16), "City desk", 28, (20, 20, 20))
    body = "Casino revenue fell\nthis quarter after\nthe city banned new\nfloor space."
    text(draw, (16, 80), body, 26, (30, 30, 30))
    news.save(directory / "news.png")

    slots = canvas(320, 480, (40, 16, 48))
    draw = ImageDraw.Draw(slots)
    draw.rectangle((30, 70, 290, 280), fill=(20, 8, 24), outline=(212, 175, 55), width=6)
    text(draw, (70, 110), "777", 72, (230, 40, 40))
    text(draw, (78, 200), "CHERRY", 28, (220, 40, 60))
    draw.rounded_rectangle((80, 320, 240, 400), 18, fill=(180, 30, 30))
    text(draw, (108, 342), "SPIN", 32, (255, 230, 120))
    slots.save(directory / "gambling.png")

    shorts = canvas(280, 500, (12, 12, 16))
    draw = ImageDraw.Draw(shorts)
    draw.polygon([(110, 180), (110, 280), (190, 230)], fill=(255, 255, 255))
    for index, color in enumerate(((240, 60, 80), (240, 240, 240), (80, 160, 240))):
        y = 140 + index * 70
        draw.ellipse((220, y, 260, y + 40), fill=color)
    text(draw, (16, 440), "For You", 24, (255, 255, 255))
    shorts.save(directory / "shorts.png")

    ocr = canvas(340, 120, (255, 255, 255))
    draw = ImageDraw.Draw(ocr)
    font = ImageFont.truetype("/usr/share/fonts/TTF/DejaVuSans-Bold.ttf", 48)
    draw.text((30, 30), "SLOTS", font=font, fill=(0, 0, 0))
    ocr.save(directory / "ocr.png")

    gradient = np.zeros((20, 30, 3), np.uint8)
    for y in range(20):
        for x in range(30):
            gradient[y, x] = (min(255, x * 8), min(255, y * 12), min(255, (x + y) * 3))
    Image.fromarray(gradient, "RGB").save(directory / "gradient.png")
    base = Image.fromarray(gradient.repeat(4, axis=0).repeat(4, axis=1), "RGB")
    base.save(directory / "base.png")
    edited = np.array(base)
    edited[0, 0] = (255, 0, 0)
    Image.fromarray(edited, "RGB").save(directory / "edit.png")
    other = canvas(120, 80, (0, 0, 180))
    draw = ImageDraw.Draw(other)
    draw.rectangle((10, 10, 50, 70), fill=(255, 255, 0))
    other.save(directory / "other.png")
    return gradient


def embeddings(path, text_sha, records):
    buf = bytearray(b"LKV1")
    buf += text_sha.encode()
    buf += struct.pack("<q", REV)
    buf += struct.pack("<I", len(records))
    for name, kind, prompts, negatives in records:
        raw = name.encode()
        buf += struct.pack("<H", len(raw))
        buf += raw
        buf += struct.pack("<B", kind)
        dim = 512
        buf += struct.pack("<HHH", len(prompts), len(negatives), dim)
        for prompt in prompts + negatives:
            encoded = prompt.encode()
            buf += struct.pack("<H", len(encoded))
            buf += encoded
        vector = [0.0] * dim
        vector[0] = 1.0
        packed = struct.pack("<" + "f" * dim, *vector)
        for _ in prompts + negatives:
            buf += packed
    path.write_bytes(buf)


def variant(name, file, digest):
    return f'''[{name}.variants.int8]
file = "{file}"
url = "fixture"
sha256 = "{digest}"
'''


def write_catalog(weights, text_sha, tok_sha, dict_sha):
    def row(name, role, extra, file):
        digest = sha256(weights / file)
        return f'''[{name}]
variant = "int8"
role = "{role}"
tokenizer = "bytes"
{extra}
[{name}.variants.int8]
file = "{file}"
url = "fixture"
sha256 = "{digest}"
'''

    falcons = row(
        "falcons",
        "specialist",
        'labels = ["normal", "nsfw"]\ninput_size = 224\nrescale = 0.00392156862745098\nnormalize = true\nmean = [0.5, 0.5, 0.5]\nstd = [0.5, 0.5, 0.5]\ncrop = "stretch"\n',
        "falcons.onnx",
    )
    five = row(
        "five",
        "specialist",
        'labels = ["drawings", "hentai", "neutral", "porn", "sexy"]\ninput_size = 224\nrescale = 0.00392156862745098\nnormalize = true\nmean = [0.5, 0.5, 0.5]\nstd = [0.5, 0.5, 0.5]\ncrop = "stretch"\n',
        "five.onnx",
    )
    clip_v = row(
        "clip_vision",
        "image_embedder",
        'input_size = 256\nrescale = 0.00392156862745098\nnormalize = false\nmean = [0.0, 0.0, 0.0]\nstd = [1.0, 1.0, 1.0]\ncrop = "shortest"\n',
        "clip_vision.onnx",
    )
    clip_t = f'''[clip_text]
variant = "int8"
role = "text_embedder"
tokenizer = "bytes"
sequence = 77

[clip_text.variants.int8]
file = "clip_text.onnx"
url = "fixture"
sha256 = "{text_sha}"
'''
    det_row = row(
        "ppocr_det",
        "ocr",
        'layout = "stretch"\ninput_size = 32\nrescale = 0.00392156862745098\nnormalize = true\nmean = [0.485, 0.456, 0.406]\nstd = [0.229, 0.224, 0.225]\ncolor = "bgr"\n',
        "det.onnx",
    )
    rec_row = f'''[ppocr_rec]
variant = "int8"
role = "ocr"
layout = "line"
input_size = 48
width = 160
rescale = 0.00392156862745098
normalize = true
mean = [0.5, 0.5, 0.5]
std = [0.5, 0.5, 0.5]
color = "bgr"
tokenizer = "bytes"
dict_file = "dict.txt"
dict_sha256 = "{dict_sha}"

[ppocr_rec.variants.int8]
file = "rec.onnx"
url = "fixture"
sha256 = "{sha256(weights / "rec.onnx")}"
'''
    mini = f'''[minilm]
variant = "int8"
role = "text_embedder"
tokenizer = "bytes"
sequence = 8

[minilm.variants.int8]
file = "minilm.onnx"
url = "fixture"
sha256 = "{sha256(weights / "minilm.onnx")}"
'''
    # tok_sha is unused for the bytes tokenizer. Kept so the caller records it.
    _ = tok_sha
    body = f'''# Fixture catalog. Scores are constants so the cascade tests can pick the line.
# CLIP text embeddings in embeddings.bin are the text tower's constant vector.
# The reference PNG tensors are the preprocessor math, not a Hugging Face processor.

[lines]
adult = 0.75
clip = 0.27

[embeddings]
file = "embeddings.bin"

{falcons}
{five}
{clip_v}
{clip_t}
{det_row}
{rec_row}
{mini}
'''
    (ROOT / "catalog.toml").write_text(body)


def main():
    weights = ROOT / "weights"
    images = ROOT / "images"
    weights.mkdir(parents=True, exist_ok=True)
    logits = [math.log(0.1), math.log(0.9)]
    five_p = [0.20, 0.10, 0.40, 0.15, 0.15]
    constant_logits(weights / "falcons.onnx", "pixel_values", [1, 3, 224, 224], "logits", logits, [1, 2])
    constant_logits(
        weights / "five.onnx",
        "pixel_values",
        [1, 3, 224, 224],
        "logits",
        [math.log(value) for value in five_p],
        [1, 5],
    )
    clip_vision(weights / "clip_vision.onnx")
    clip_text(weights / "clip_text.onnx")
    minilm(weights / "minilm.onnx")
    det(weights / "det.onnx")
    rec(weights / "rec.onnx")
    (weights / "dict.txt").write_text("s\nl\no\nt\n")
    gradient = scenes(images)
    vit = nchw(gradient, 224, True, "stretch")
    clip = nchw(gradient, 256, False, "shortest")
    ref = ROOT / "reference"
    ref.mkdir(exist_ok=True)
    vit.tofile(ref / "vit.bin")
    clip.tofile(ref / "clip.bin")
    text_sha = sha256(weights / "clip_text.onnx")
    prompts = [
        ("adult", 1, [], []),
        (
            "gambling",
            2,
            ["cherries on a slot machine", "a slot machine with a spin button"],
            [
                "a settings screen",
                "a map",
                "a chat conversation",
                "a news article about a casino",
            ],
        ),
        (
            "shortform",
            2,
            ["a vertical short video player", "a like button"],
            [
                "a settings screen",
                "a map",
                "a chat conversation",
                "a news article about a casino",
            ],
        ),
    ]
    embeddings(ROOT / "embeddings.bin", text_sha, prompts)
    write_catalog(weights, text_sha, sha256(weights / "clip_text.onnx"), sha256(weights / "dict.txt"))
    from onnx.checker import check_model

    for path in sorted(weights.glob("*.onnx")):
        check_model(path.read_bytes())
        print(path.name, path.stat().st_size)


if __name__ == "__main__":
    main()
