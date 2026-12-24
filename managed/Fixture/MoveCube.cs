// SPDX-License-Identifier: MPL-2.0
using Cairn.Managed;

public sealed class MoveCube : Behaviour
{
    private int _updates;
    public override void Start(in Frame frame){ _updates=0; }
    public override TransformDelta Update(in Frame frame)
    {
#if BROKEN
        throw new InvalidOperationException("intentional candidate error");
#else
        _updates++;
        var d=TransformDelta.Identity;
#if FAST
        d.PositionOffset.X=frame.DeltaTime*2;
#else
        d.PositionOffset.X=frame.DeltaTime;
#endif
        d.PositionOffset.Y=_updates;
        if(frame.Input.HasFlag(Input.Right))d.PositionOffset.Z=1;
        return d;
#endif
    }
}
