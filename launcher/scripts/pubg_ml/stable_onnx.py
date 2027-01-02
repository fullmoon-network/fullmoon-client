"""Replace ONNX InstanceNormalization with explicit two-pass f64 statistics.

Algebraically the same per-instance, per-channel normalisation, including the
original scale, bias, and epsilon. The float64 statistics avoid backend-specific
float32 sum / sum-of-squares cancellation on low-contrast captures. Other nodes
and all trained parameters are preserved. This is an offline model conversion,
not a runtime dependency. Requires the pre-provisioned `onnx` Python package.
"""
import argparse
from pathlib import Path
import onnx
from onnx import helper as H, TensorProto as T


def convert(source, target):
    model=onnx.load(source)
    nodes=[]
    for node in model.graph.node:
        if node.op_type != 'InstanceNormalization':
            nodes.append(node)
            continue
        prefix=node.name+'/stable/'
        x,scale,bias=node.input
        eps=next((a.f for a in node.attribute if a.name=='epsilon'),1e-5)
        def n(op,ins,name,**attrs):
            out=prefix+name
            nodes.append(H.make_node(op,ins,[out],name=out,**attrs))
            return out
        xd=n('Cast',[x],'x64',to=T.DOUBLE)
        mean=n('ReduceMean',[xd],'mean64',axes=[2,3],keepdims=1)
        diff=n('Sub',[xd,mean],'diff64')
        sq=n('Mul',[diff,diff],'sq64')
        var=n('ReduceMean',[sq],'variance64',axes=[2,3],keepdims=1)
        e=n('Constant',[],'epsilon',value=H.make_tensor('eps',T.DOUBLE,[],[eps]))
        denom=n('Sqrt',[n('Add',[var,e],'regularized')],'denominator')
        norm=n('Cast',[n('Div',[diff,denom],'normalized64')],'normalized',to=T.FLOAT)
        axes=n('Constant',[],'axes',value=H.make_tensor('axes',T.INT64,[3],[0,2,3]))
        ss=n('Unsqueeze',[scale,axes],'scale')
        bs=n('Unsqueeze',[bias,axes],'bias')
        scaled=n('Mul',[norm,ss],'scaled')
        nodes.append(H.make_node('Add',[scaled,bs],list(node.output),name=node.name))
    del model.graph.node[:]
    model.graph.node.extend(nodes)
    onnx.checker.check_model(model)
    onnx.save(model,target)


if __name__=='__main__':
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('source',type=Path);ap.add_argument('target',type=Path)
    args=ap.parse_args()
    if args.target.exists():
        raise FileExistsError(args.target)
    convert(str(args.source),str(args.target))
