// SPDX-License-Identifier: MPL-2.0
using Cairn.Managed;

/// Exercises the scene API. The Rust test checks the resulting scene.
public sealed class WorldProbe : Behaviour
{
    private int _updates, _stays;
    public override void Start(in Frame frame)
    {
        // Only the authored probe spawns; copies of it just count their updates.
        if (World.Find("Copy") is not null) return;
        var copy = World.CreateEmpty("Copy", new Vec3(0, 50, 0));
        if (copy.Name != "Copy" || !copy.Exists) throw new InvalidOperationException("spawn");
    }
    public override void OnTriggerEnter(Entity other)
    {
        World.CreateEmpty($"enter {Entity.Name} {other.Name}", Vec3.Zero);
        if (other.Tag == "Pickup") other.Destroy();
    }
    public override void OnTriggerStay(Entity other) => _stays++;
    public override void OnTriggerExit(Entity other) =>
        World.CreateEmpty($"exit {Entity.Name} {other.Exists} {_stays}", Vec3.Zero);

    public override TransformDelta Update(in Frame frame)
    {
        _updates++;
        Entity.Color = new Vec3(_updates, 0, 0);
        if (frame.Input.HasFlag(Input.Forward) &&
            World.Raycast(Entity.WorldPosition, new Vec3(0, 0, 1), 100, out var hit, ignore: Entity))
        {
            hit.Entity.Damage(25);
            hit.Entity.Position = hit.Point;
            hit.Entity.Opacity = hit.Entity.Opacity / 2;
        }
        if (frame.Input.HasFlag(Input.Left)) World.Instantiate(Entity, new Vec3(0, 80, 0));
        if (frame.Input.HasFlag(Input.Right))
        {
            // Everything before the exception must be undone.
            World.CreateCube("Leak", Vec3.Zero);
            Entity.Position = new Vec3(999, 999, 999);
            throw new InvalidOperationException("intentional update error");
        }
        return TransformDelta.Identity;
    }
}
