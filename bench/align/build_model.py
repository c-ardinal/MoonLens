"""LaBSE の語句対応用モデル（第 8 層切出し・埋込表のみ int8）と語彙の生成。

入力：Hugging Face `Xenova/LaBSE` の `onnx/model.onnx` と `tokenizer.json`（curl で取得）。
出力：`labse-align-l8.onnx`、`labse-vocab.txt`（GitHub Releases `models-labse-align-v1` へ掲載）。

    python -I build_model.py <model.onnx> <tokenizer.json> <出力先>

依存：onnx、onnxruntime（量子化のみ）。torch は不要。
"""

import json
import os
import sys

import onnx
from onnxruntime.quantization import QuantType, quantize_dynamic

LAYER = 8


def main(model_path: str, tokenizer_path: str, out_dir: str) -> None:
    os.makedirs(out_dir, exist_ok=True)
    m = onnx.load(model_path)
    out = f"/encoder/layer.{LAYER - 1}/output/LayerNorm/Add_1_output_0"
    m.graph.value_info.append(onnx.helper.make_tensor_value_info(out, onnx.TensorProto.FLOAT, None))
    cut = onnx.utils.Extractor(m).extract_model([i.name for i in m.graph.input], [out])
    tmp = os.path.join(out_dir, "l8.onnx")
    onnx.save(cut, tmp)
    # 行列演算は fp32 のまま（全体の int8 化は対応精度が劣化）、埋込表（Gather）のみ int8。
    quantize_dynamic(tmp, os.path.join(out_dir, "labse-align-l8.onnx"), weight_type=QuantType.QUInt8, op_types_to_quantize=["Gather"])
    os.remove(tmp)

    vocab = json.load(open(tokenizer_path, encoding="utf-8"))["model"]["vocab"]
    tokens = sorted(vocab.items(), key=lambda kv: kv[1])
    assert [i for _, i in tokens] == list(range(len(tokens)))
    with open(os.path.join(out_dir, "labse-vocab.txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(t for t, _ in tokens) + "\n")


if __name__ == "__main__":
    main(*sys.argv[1:4])
