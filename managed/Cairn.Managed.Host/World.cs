// SPDX-License-Identifier: MPL-2.0
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text;

namespace Cairn.Managed;

/// <summary>
/// Live reference to a scene entity. Reads and writes go straight to the running scene.
/// Usable only on the engine thread, inside Start, Update and the trigger callbacks.
/// </summary>
public sealed class Entity : IEquatable<Entity>
{
    public ulong Id { get; }
    internal Entity(ulong id) => Id = id;

    /// <summary>False once the entity was destroyed. Other members then throw.</summary>
    public bool Exists => Native.TryState(Id, out _);
    public string Name => Native.Text(Id, TextField.Name);
    public string Tag => Native.Text(Id, TextField.Tag);
    public Entity? Parent => State.Parent is var id and not 0 ? new Entity(id) : null;

    /// <summary>Position relative to the parent (same space as <see cref="Frame.Position"/>).</summary>
    public Vec3 Position { get => State.Position; set => Set(Field.Position, value); }
    public Vec3 RotationDegrees { get => State.Rotation; set => Set(Field.Rotation, value); }
    public Vec3 Scale { get => State.Scale; set => Set(Field.Scale, value); }
    public Vec3 WorldPosition => State.WorldPosition;
    public Vec3 Color { get => State.Color; set => Set(Field.Color, value); }
    /// <summary>1 is solid, 0 invisible. Works for cubes and imported models.</summary>
    public float Opacity { get => State.Opacity; set => Set(Field.Opacity, new Vec3(value, 0, 0)); }
    public bool Visible { get => Has(1); set => Set(Field.Visible, new Vec3(value ? 1 : 0, 0, 0)); }

    public bool HasHealth => Has(2);
    public bool IsAlive => Has(4);
    public bool HasRigidbody => Has(8);
    public bool HasCollider => Has(16);
    public bool IsTrigger => Has(32);

    /// <summary>Current health; 0 without a Health component. Setting requires the component.</summary>
    public float Health { get => State.Health; set => Set(Field.Health, new Vec3(value, 0, 0)); }
    public float MaxHealth => State.MaxHealth;
    /// <summary>Applies physical damage through armor, shield and invulnerability rules.</summary>
    public void Damage(float amount) => Set(Field.Damage, new Vec3(amount, 0, 0));

    /// <summary>Removes the entity and its children when the current script pass ends.</summary>
    public void Destroy() => Native.Destroy(Id);

    private EntityState State => Native.State(Id);
    private bool Has(uint flag) => (State.Flags & flag) != 0;
    private void Set(Field field, Vec3 value) => Native.Set(Id, field, value);

    public bool Equals(Entity? other) => other is not null && other.Id == Id;
    public override bool Equals(object? other) => Equals(other as Entity);
    public override int GetHashCode() => Id.GetHashCode();
    public static bool operator ==(Entity? a, Entity? b) => a?.Id == b?.Id;
    public static bool operator !=(Entity? a, Entity? b) => !(a == b);
    public override string ToString() => $"Entity {Id}";
}

public readonly record struct RayHit(Entity Entity, Vec3 Point, Vec3 Normal, float Distance);

/// <summary>Scene queries and entity creation. Same call rules as <see cref="Entity"/>.</summary>
public static class World
{
    /// <summary>First entity with this exact name, or null.</summary>
    public static Entity? Find(string name) => First(Native.Find(TextField.Name, name));
    public static Entity? FindByTag(string tag) => First(Native.Find(TextField.Tag, tag));
    public static Entity[] FindAll(string name) => Wrap(Native.Find(TextField.Name, name));
    public static Entity[] FindAllByTag(string tag) => Wrap(Native.Find(TextField.Tag, tag));
    public static Entity? FromId(ulong id) => Native.TryState(id, out _) ? new Entity(id) : null;

    public static Entity CreateEmpty(string name, Vec3 position) => new(Native.Spawn(0, 0, name, position));
    public static Entity CreateCube(string name, Vec3 position) => new(Native.Spawn(1, 0, name, position));
    /// <summary>Copies an entity with its children. The copy stays under the same parent.</summary>
    public static Entity Instantiate(Entity source, Vec3 position) =>
        new(Native.Spawn(2, source.Id, "", position));

    /// <summary>
    /// Closest solid hit by a ray: visible box colliders and cube meshes. A box that already contains
    /// the origin is skipped, and so is <paramref name="ignore"/> with its children.
    /// </summary>
    public static bool Raycast(Vec3 origin, Vec3 direction, float maxDistance, out RayHit hit,
        Entity? ignore = null, bool includeTriggers = false)
    {
        var query = new RayQuery
        {
            Origin = origin, Direction = direction, MaxDistance = maxDistance,
            IncludeTriggers = includeTriggers ? 1u : 0u, Ignore = ignore?.Id ?? 0,
        };
        if (!Native.Raycast(query, out var raw)) { hit = default; return false; }
        hit = new RayHit(new Entity(raw.Entity), raw.Point, raw.Normal, raw.Distance);
        return true;
    }

    private static Entity? First(ulong[] ids) => ids.Length == 0 ? null : new Entity(ids[0]);
    private static Entity[] Wrap(ulong[] ids) => Array.ConvertAll(ids, id => new Entity(id));
}

internal enum TextField { Name = 0, Tag = 1 }
internal enum Field { Position = 0, Rotation = 1, Scale = 2, Color = 3, Visible = 4, Health = 5, Damage = 6, Opacity = 7 }

// Layouts mirror crates/cairn-script-core/src/managed/api.rs.
[StructLayout(LayoutKind.Sequential)]
internal struct EntityState
{
    public ulong Parent;
    public uint Flags;
    public float Health, MaxHealth;
    public Vec3 Position, Rotation, Scale, WorldPosition, Color;
    public float Opacity;
}
[StructLayout(LayoutKind.Sequential)]
internal struct RayQuery
{
    public ulong Ignore;
    public Vec3 Origin, Direction;
    public float MaxDistance;
    public uint IncludeTriggers;
}
[StructLayout(LayoutKind.Sequential)]
internal struct RawHit
{
    public ulong Entity;
    public Vec3 Point, Normal;
    public float Distance;
}
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct HostApi
{
    public uint Version, Size;
    public delegate* unmanaged[Cdecl]<ulong, EntityState*, int> Get;
    public delegate* unmanaged[Cdecl]<ulong, int, Vec3*, int> Set;
    public delegate* unmanaged[Cdecl]<ulong, int, byte*, int, int> Text;
    public delegate* unmanaged[Cdecl]<int, byte*, int, ulong*, int, int> Find;
    public delegate* unmanaged[Cdecl]<int, ulong, byte*, int, Vec3*, ulong*, int> Spawn;
    public delegate* unmanaged[Cdecl]<ulong, int> Destroy;
    public delegate* unmanaged[Cdecl]<RayQuery*, RawHit*, int> Raycast;
}

internal static unsafe class Native
{
    private const int NotFound = -1, Unavailable = -2, Invalid = -3;
    private static HostApi _api;
    private static volatile bool _bound;

    internal static void Bind(in HostApi api) { _api = api; _bound = true; }

    private static ref readonly HostApi Api
    {
        get
        {
            if (!_bound) throw new InvalidOperationException("The engine API is not connected");
            return ref _api;
        }
    }
    private static int Check(int code, ulong id, string what) => code switch
    {
        >= 0 => code,
        NotFound => throw new InvalidOperationException($"Entity {id} no longer exists"),
        Unavailable => throw new InvalidOperationException(
            "The scene is available only on the engine thread, inside Start, Update and trigger callbacks"),
        Invalid => throw new ArgumentException($"Invalid value or missing component: {what} (entity {id})"),
        _ => throw new InvalidOperationException($"Engine call failed: {what} (entity {id})"),
    };

    internal static bool TryState(ulong id, out EntityState state)
    {
        EntityState s = default;
        int code = Api.Get(id, &s);
        state = s;
        if (code == NotFound) return false;
        Check(code, id, "read");
        return true;
    }
    internal static EntityState State(ulong id)
    {
        EntityState s = default;
        Check(Api.Get(id, &s), id, "read");
        return s;
    }
    internal static void Set(ulong id, Field field, Vec3 value) =>
        Check(Api.Set(id, (int)field, &value), id, field.ToString());
    internal static void Destroy(ulong id) => Check(Api.Destroy(id), id, "Destroy");

    [SkipLocalsInit]
    internal static string Text(ulong id, TextField field)
    {
        const int small = 256;
        byte* local = stackalloc byte[small];
        int length = Check(Api.Text(id, (int)field, local, small), id, field.ToString());
        if (length <= small) return Encoding.UTF8.GetString(local, length);
        var buffer = new byte[length];
        fixed (byte* p = buffer)
            length = Math.Min(length, Check(Api.Text(id, (int)field, p, buffer.Length), id, field.ToString()));
        return Encoding.UTF8.GetString(buffer, 0, length);
    }
    [SkipLocalsInit]
    internal static ulong[] Find(TextField field, string text)
    {
        const int small = 64;
        var key = Encoding.UTF8.GetBytes(text);
        ulong* local = stackalloc ulong[small];
        fixed (byte* k = key)
        {
            int count = Check(Api.Find((int)field, k, key.Length, local, small), 0, "Find");
            if (count <= small) return new ReadOnlySpan<ulong>(local, count).ToArray();
            var all = new ulong[count];
            fixed (ulong* p = all) Check(Api.Find((int)field, k, key.Length, p, count), 0, "Find");
            return all;
        }
    }
    internal static ulong Spawn(int kind, ulong source, string name, Vec3 position)
    {
        var key = Encoding.UTF8.GetBytes(name);
        ulong id = 0;
        fixed (byte* k = key) Check(Api.Spawn(kind, source, k, key.Length, &position, &id), source, "create");
        return id;
    }
    internal static bool Raycast(RayQuery query, out RawHit hit)
    {
        RawHit h = default;
        int code = Check(Api.Raycast(&query, &h), query.Ignore, "Raycast");
        hit = h;
        return code == 1;
    }
}
