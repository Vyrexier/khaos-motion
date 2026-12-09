"""Export Practical-RIFE 4.25 (MIT, hzwer) to ONNX for Khaos Motion.

Inputs: img0, img1 (1, 3, H, W) float 0..1, H and W multiples of 128; t (1, 1, 1, 1) 0..1.
Output: frame (1, 3, H, W) at time t between them. H and W stay dynamic.
Usage: python export_rife.py <train_log dir of the 4.25 zip> <Practical-RIFE checkout> <out.onnx>
Needs: torch (CPU is enough), onnx, onnxruntime, numpy. The weights: RIFE_v4.25 from the
Practical-RIFE README (MIT). The check at the end runs the ONNX file at another size against PyTorch.
"""
import sys
import torch
import torch.nn as nn
import torch.nn.functional as F

log_dir, code_dir, out = sys.argv[1], sys.argv[2], sys.argv[3]
sys.path.insert(0, log_dir)
sys.path.insert(0, code_dir)  # model.warplayer
import IFNet_HDv3 as ifn  # noqa: E402  (needs model.warplayer only for its warp, replaced below)


def warp(img, flow):
    # same as model/warplayer.warp, but the grid comes from tensor ops so sizes stay dynamic
    ones = torch.ones_like(flow[:, :1])
    xs = ones.cumsum(3) - 1.0
    ys = ones.cumsum(2) - 1.0
    w = xs[:, :, :1, -1:]  # W - 1
    h = ys[:, :, -1:, :1]  # H - 1
    gx = xs / w * 2.0 - 1.0 + flow[:, 0:1] / (w / 2.0)
    gy = ys / h * 2.0 - 1.0 + flow[:, 1:2] / (h / 2.0)
    g = torch.cat([gx, gy], 1).permute(0, 2, 3, 1)
    return F.grid_sample(img, g, mode="bilinear", padding_mode="border", align_corners=True)


class Rife(nn.Module):
    def __init__(self, net):
        super().__init__()
        self.net = net

    def forward(self, img0, img1, t):
        n = self.net
        ts = torch.zeros_like(img0[:, :1]) + t
        f0, f1 = n.encode(img0), n.encode(img1)
        blocks = [n.block0, n.block1, n.block2, n.block3, n.block4]
        scales = [16, 8, 4, 2, 1]
        flow = mask = feat = None
        w0, w1 = img0, img1
        for i in range(5):
            if flow is None:
                flow, mask, feat = blocks[i](torch.cat((img0, img1, f0, f1, ts), 1), None, scale=scales[i])
            else:
                wf0, wf1 = warp(f0, flow[:, :2]), warp(f1, flow[:, 2:4])
                fd, mask, feat = blocks[i](torch.cat((w0, w1, wf0, wf1, ts, mask, feat), 1), flow, scale=scales[i])
                flow = flow + fd
            w0, w1 = warp(img0, flow[:, :2]), warp(img1, flow[:, 2:4])
        m = torch.sigmoid(mask)
        return (w0 * m + w1 * (1 - m)).clamp(0, 1)


net = ifn.IFNet()
state = torch.load(f"{log_dir}/flownet.pkl", map_location="cpu", weights_only=True)
state = {k.replace("module.", ""): v for k, v in state.items()}
missing, extra = net.load_state_dict(state, strict=False)
assert not missing, missing
net.eval()
model = Rife(net).eval()

a = torch.rand(1, 3, 256, 384)
b = torch.rand(1, 3, 256, 384)
t = torch.full((1, 1, 1, 1), 0.5)
with torch.no_grad():
    torch.onnx.export(
        model,
        (a, b, t),
        out,
        input_names=["img0", "img1", "t"],
        output_names=["frame"],
        dynamic_axes={"img0": {2: "h", 3: "w"}, "img1": {2: "h", 3: "w"}, "frame": {2: "h", 3: "w"}},
        opset_version=17,
        dynamo=False,
    )
print("exported", out)

# check: the ONNX file at another size gives the same picture as PyTorch (and as the original warp)
import numpy as np  # noqa: E402
import onnxruntime as ort  # noqa: E402

from model.warplayer import warp as warp_orig  # noqa: E402

x0, x1 = torch.rand(1, 3, 384, 640), torch.rand(1, 3, 384, 640)
fl = torch.randn(1, 2, 384, 640) * 5
assert torch.allclose(warp(x0, fl), warp_orig(x0, fl), atol=1e-4), "warp differs"
tt = torch.full((1, 1, 1, 1), 0.3)
with torch.no_grad():
    ref = model(x0, x1, tt).numpy()
    orig = net(torch.cat((x0, x1), 1), 0.3, [16, 8, 4, 2, 1])[2][4].clamp(0, 1).numpy()
sess = ort.InferenceSession(out, providers=["CPUExecutionProvider"])
got = sess.run(None, {"img0": x0.numpy(), "img1": x1.numpy(), "t": tt.numpy()})[0]
print("onnx vs torch max diff:", float(np.abs(got - ref).max()), " wrapper vs original:", float(np.abs(ref - orig).max()))
