# python-ok: Blender bpy API
"""Check an exported Sim in Blender and render a PNG beside the GLB."""

import sys
import tomllib
from pathlib import Path

import bpy

sys.path.insert(0, str(Path(__file__).resolve().parent))
from ts4forge_import import arguments, import_sim, mesh_bounds, render_png


def check(path, output):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    objects = import_sim(path)
    rigs = [obj for obj in objects if obj.type == "ARMATURE"]
    meshes = [obj for obj in objects if obj.type == "MESH"]
    errors = []
    if len(rigs) != 1:
        errors.append(f"expected one armature, found {len(rigs)}")
    elif len(rigs[0].data.bones) <= 50:
        errors.append(f"expected more than 50 bones, found {len(rigs[0].data.bones)}")
    if not meshes:
        errors.append("no mesh objects")
    for mesh in meshes:
        rig = mesh.find_armature()
        if rig not in rigs or not mesh.vertex_groups:
            errors.append(f"{mesh.name} has no armature or skin weights")
        else:
            groups = {g.index for g in mesh.vertex_groups if rig.data.bones.get(g.name)}
            if any(not any(g.group in groups and g.weight > 0 for g in v.groups)
                   for v in mesh.data.vertices):
                errors.append(f"{mesh.name} has vertices without a positive bone weight")
        if not mesh.data.materials:
            errors.append(f"{mesh.name} has no material")
        for mat in mesh.data.materials:
            if not (mat and mat.node_tree and any(
                    n.type == "TEX_IMAGE" and n.image and n.image.size[0] > 0
                    for n in mat.node_tree.nodes)):
                errors.append(f"{mesh.name} has a material without a readable image")

    spec_path = path.with_name("sim.toml")
    spec = tomllib.loads(spec_path.read_text(encoding="utf-8")) if spec_path.is_file() else {}
    age = spec.get("age", "adult").lower().replace("_", "").replace("-", "")
    if meshes and spec.get("species", "human").lower() == "human" and age in {
            "adult", "youngadult", "ya", "elder"}:
        low, high = mesh_bounds(meshes)
        height = high.z - low.z
        if not 1.6 <= height <= 2.0:
            errors.append(f"adult height is {height:.3f} m, expected 1.6 to 2.0 m")
    walk = None
    if rigs:
        walk = check_animations(rigs[0], path, errors)
    if errors:
        raise ValueError("\n".join(errors))
    render_png(output or path.with_suffix(".check.png"))
    if walk:
        rig, action, frame = walk
        play(rig, action, frame)
        render_png(path.with_suffix(".walk.png"))



def play(rig, action, frame):
    data = rig.animation_data or rig.animation_data_create()
    for track in list(data.nla_tracks):
        track.mute = True
    data.action = action
    if hasattr(data, "action_suitable_slots") and data.action_suitable_slots:
        data.action_slot = data.action_suitable_slots[0]
    bpy.context.scene.frame_set(int(frame))


def check_animations(rig, path, errors):
    """Every animation of the GLB is an action; the walk must move the skeleton."""
    actions = list(bpy.data.actions)
    names = sorted(a.name for a in actions)
    print("BLENDER-ANIMATIONS", len(actions), ", ".join(names), flush=True)
    if path.suffix.lower() != ".glb":
        return None
    if not actions:
        errors.append("no animations in the GLB")
        return None
    walk = next((a for a in actions if "walk" in a.name.casefold()), None)
    if walk is None:
        errors.append("no walk animation")
        return None
    start, end = walk.frame_range
    play(rig, walk, start)
    before = [b.matrix.translation.copy() for b in rig.pose.bones]
    middle = (start + end) / 2
    play(rig, walk, middle)
    after = [b.matrix.translation.copy() for b in rig.pose.bones]
    moved = max((a - b).length for a, b in zip(before, after))
    print(f"BLENDER-WALK frames {start:.0f}-{end:.0f} max bone move {moved:.3f} m", flush=True)
    if moved < 0.01:
        errors.append(f"walk moves no bone (max {moved:.4f} m)")
    head = rig.pose.bones.get("b__Head__")
    below = {b.name for b in head.children_recursive} if head else set()

    def face_pose(action, frame):
        """Face bone positions relative to the head, so body motion cancels out."""
        play(rig, action, frame)
        inverse = head.matrix.inverted()
        return {n: (inverse @ rig.pose.bones[n].matrix).translation.copy() for n in below}

    idle = next((a for a in actions if "idle" in a.name.casefold()
                 and not a.name.endswith("_face")), None)
    idle_face = face_pose(idle, sum(idle.frame_range) / 2) if idle and head else None
    for face in (a for a in actions if a.name.endswith("_face")):
        start, end = face.frame_range
        play(rig, face, start)
        rest = {b.name: b.matrix.translation.copy() for b in rig.pose.bones}
        play(rig, face, (start + end) / 2)
        body = max(((rig.pose.bones[n].matrix.translation - m).length
                    for n, m in rest.items() if n not in below and n != "b__Head__"), default=0)
        # Mood poses hold one expression, so compare the face with the idle face, not over time.
        pose = face_pose(face, (start + end) / 2) if idle_face else {}
        expression = max(((pose[n] - idle_face[n]).length for n in pose), default=0)
        print(f"BLENDER-FACE {face.name} differs from idle by {expression:.4f} m", flush=True)
        print(f"BLENDER-FACE {face.name} body move {body:.4f} m", flush=True)
        if body > 0.001:
            errors.append(f"{face.name} moves body bones ({body:.4f} m)")
        if expression < 0.005:
            errors.append(f"{face.name} shows the idle face (differs by {expression:.4f} m)")
    return rig, walk, middle

if __name__ == "__main__":
    try:
        args = arguments()
        check(args.file, args.render)
    except Exception as error:
        print(f"BLENDER-CHECK failed\n{error}", file=sys.stderr, flush=True)
        sys.exit(1)
    print("BLENDER-CHECK ok", flush=True)
