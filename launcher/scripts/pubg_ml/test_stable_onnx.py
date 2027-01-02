"""Backend-independent two-pass statistics preserve scale, bias and epsilon."""
from pathlib import Path
import tempfile
import unittest
import numpy as np
import onnx
from onnx import TensorProto as T, helper as H, numpy_helper
import onnxruntime as ort
from stable_onnx import convert


class StableNormalizationTest(unittest.TestCase):
    def test_constant_low_contrast_and_parameters(self):
        scale = np.array([1., 2., -.5], np.float32)
        bias = np.array([.25, -.5, 1.], np.float32)
        eps = np.float32(1e-4)
        node = H.make_node('InstanceNormalization', ['x', 'scale', 'bias'], ['y'],
                           name='normalization', epsilon=float(eps))
        graph = H.make_graph([node], 'normalization-test',
                             [H.make_tensor_value_info('x', T.FLOAT, [1, 3, 4, 6])],
                             [H.make_tensor_value_info('y', T.FLOAT, [1, 3, 4, 6])],
                             [numpy_helper.from_array(scale, 'scale'),
                              numpy_helper.from_array(bias, 'bias')])
        model = H.make_model(graph, opset_imports=[H.make_opsetid('', 17)], ir_version=8)
        with tempfile.TemporaryDirectory() as directory:
            source, target = [Path(directory)/name for name in ['source.onnx', 'target.onnx']]
            onnx.save(model, source)
            convert(source, target)
            fixed = onnx.load(target)
            self.assertNotIn('InstanceNormalization', [n.op_type for n in fixed.graph.node])
            self.assertEqual([p.SerializeToString() for p in model.graph.initializer],
                             [p.SerializeToString() for p in fixed.graph.initializer])
            opt = ort.SessionOptions()
            opt.intra_op_num_threads, opt.inter_op_num_threads = 1, 1
            session = ort.InferenceSession(str(target), opt, providers=['CPUExecutionProvider'])
            rng = np.random.default_rng(1)
            for amplitude in [0., 1e-6, 1e-3, 1.]:
                x = (np.float32(.9)+rng.normal(0, amplitude, (1, 3, 4, 6))).astype(np.float32)
                xd = x.astype(np.float64)
                centered = xd-xd.mean(axis=(2, 3), keepdims=True)
                variance = (centered*centered).mean(axis=(2, 3), keepdims=True)
                norm = (centered/np.sqrt(variance+float(eps))).astype(np.float32)
                expected = norm*scale[None, :, None, None]+bias[None, :, None, None]
                actual = session.run(['y'], dict(x=x))[0]
                np.testing.assert_allclose(actual, expected, rtol=0, atol=1e-6)


if __name__ == '__main__':
    unittest.main()
