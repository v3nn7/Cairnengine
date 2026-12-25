// SPDX-License-Identifier: MPL-2.0
using System.Runtime.InteropServices;

namespace Cairn.Managed;

[StructLayout(LayoutKind.Sequential)]
public struct Vec3(float x, float y, float z)
{
    public float X = x, Y = y, Z = z;
    public static Vec3 Zero => new(0,0,0);
    public static Vec3 One => new(1,1,1);
}

[Flags]
public enum Input : uint { None=0, Forward=1, Back=2, Left=4, Right=8, Jump=16 }

/// <summary>One read-only snapshot of a script's own entity and available frame input.</summary>
[StructLayout(LayoutKind.Sequential)]
public struct Frame
{
    public uint Version;
    public Input Input;
    public ulong EntityId;
    public float DeltaTime, ElapsedTime;
    public Vec3 Position, RotationDegrees, Scale;
}

[StructLayout(LayoutKind.Sequential)]
public struct TransformDelta
{
    public Vec3 PositionOffset, RotationOffsetDegrees, ScaleMultiplier;
    public static TransformDelta Identity => new() { ScaleMultiplier=Vec3.One };
}

/// <summary>Trusted game code. The host applies returned deltas once, not direct scene mutation.</summary>
public abstract class Behaviour
{
    /// <summary>The entity this script is attached to. Set before Start, not in the constructor.</summary>
    public Entity Entity { get; internal set; } = null!;
    public virtual void Start(in Frame frame) { }
    public abstract TransformDelta Update(in Frame frame);
    /// <summary>
    /// Trigger callbacks run before Update, on the scripts of both the trigger and the entity inside it.
    /// </summary>
    public virtual void OnTriggerEnter(Entity other) { }
    public virtual void OnTriggerStay(Entity other) { }
    /// <summary>The other entity may already be destroyed; check Exists before using it.</summary>
    public virtual void OnTriggerExit(Entity other) { }
    /// <summary>Final cleanup. The scene is no longer accessible here.</summary>
    public virtual void Destroy() { }
}
