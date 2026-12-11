# python-ok: Blender bpy API
"""Import a ts4forge GLB, prepare its materials, and frame the Sim for Eevee."""

import argparse
import sys
from pathlib import Path

import bpy
from mathutils import Vector


def mesh_bounds(meshes):
    points = [obj.matrix_world @ Vector(corner) for obj in meshes for corner in obj.bound_box]
    if not points:
        raise ValueError("The imported scene has no mesh bounds")
    return tuple(Vector([fn(p[i] for p in points) for i in range(3)]) for fn in (min, max))


def setup_materials(meshes):
    hair = {mat for obj in meshes if "hair" in obj.name.casefold()
            for mat in obj.data.materials if mat}
    materials = {mat for obj in meshes for mat in obj.data.materials if mat}
    for mat in materials:
        tree = mat.node_tree
        if not tree:
            continue
        is_hair = mat in hair or "hair" in mat.name.casefold()
        if is_hair:
            mat.use_backface_culling = False
            if hasattr(mat, "surface_render_method"):
                mat.surface_render_method = "DITHERED"
            else:
                mat.blend_method = "HASHED"
        images = [node for node in tree.nodes if node.type == "TEX_IMAGE" and node.image]
        for shader in (node for node in tree.nodes if node.type == "BSDF_PRINCIPLED"):
            # Keep the importer's KHR_materials_specular wiring, including any factor nodes.
            tint = shader.inputs.get("Specular Tint")
            strength = shader.inputs.get("Specular IOR Level") or shader.inputs.get("Specular")
            if not any(socket and socket.is_linked for socket in (tint, strength)):
                spec = next((n for n in images if "specular" in n.image.name.casefold()), None)
                if spec:
                    socket = tint if tint and tint.type == "RGBA" else strength
                    if socket:
                        tree.links.new(spec.outputs["Color"], socket)
            if is_hair:
                alpha = shader.inputs.get("Alpha")
                diffuse = next((n for n in images if "diffuse" in n.image.name.casefold()), None)
                if alpha and diffuse:
                    # Bypass the hard cutoff inserted by a glTF MASK import for soft hair edges.
                    tree.links.new(diffuse.outputs["Alpha"], alpha)


def aim(obj, target):
    obj.rotation_euler = (target - obj.location).to_track_quat("-Z", "Y").to_euler()


def frame_scene(meshes):
    scene = bpy.context.scene
    low, high = mesh_bounds(meshes)
    center = (low + high) * 0.5
    size = max(high - low)
    if size <= 0:
        raise ValueError("The imported meshes have zero extent")

    camera = bpy.data.objects.new("Sim camera", bpy.data.cameras.new("Sim camera"))
    scene.collection.objects.link(camera)
    camera.location = center + Vector((0, -2.5 * size, 0))
    aim(camera, center)
    camera.data.type = "ORTHO"
    camera.data.ortho_scale = size * 1.15
    camera.data.clip_end = max(100, size * 6)
    scene.camera = camera
    scene.render.resolution_x = scene.render.resolution_y = 1024
    scene.render.resolution_percentage = 100
    for name, offset, power in (
        ("Key", (-1, -1.5, 1.3), 200),
        ("Fill", (1.1, -1, 0.6), 95),
        ("Rim", (0.2, 1.2, 1.1), 240),
    ):
        light = bpy.data.lights.new(name, "AREA")
        light.energy = power * size**2
        light.shape = "DISK"
        light.size = size
        obj = bpy.data.objects.new(name, light)
        scene.collection.objects.link(obj)
        obj.location = center + Vector(offset) * size
        aim(obj, center)


def render_png(output):
    import gpu

    if hasattr(gpu, "init"):
        gpu.init()  # Blender 5 background mode starts without a GPU context.
    renderer = gpu.platform.renderer_get()
    vendor = gpu.platform.vendor_get()
    if "nvidia" not in f"{vendor} {renderer}".casefold():
        raise RuntimeError(f"Eevee requires the NVIDIA adapter; Blender selected {vendor} {renderer}")
    scene = bpy.context.scene
    for engine in ("BLENDER_EEVEE_NEXT", "BLENDER_EEVEE"):
        try:
            scene.render.engine = engine
            break
        except TypeError:
            continue
    else:
        raise RuntimeError("This Blender build has no Eevee renderer")
    output = Path(output).resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    scene.render.image_settings.file_format = "PNG"
    scene.render.filepath = str(output)
    status = bpy.ops.render.render(write_still=True)
    if "FINISHED" not in status or not output.is_file():
        raise RuntimeError(f"Eevee did not produce {output}")


def import_sim(path, render=None):
    """Return the newly imported objects and optionally render a PNG."""
    existing = set(bpy.data.objects)
    result = bpy.ops.import_scene.gltf(filepath=str(Path(path).resolve()))
    if "FINISHED" not in result:
        raise RuntimeError(f"Blender could not import {path}")
    objects = [obj for obj in bpy.data.objects if obj not in existing]
    # Blender 5 glTF import adds bone display shapes (an "Icosphere"); they are not part of the Sim.
    shapes = {pb.custom_shape for obj in objects if obj.type == "ARMATURE"
              for pb in obj.pose.bones if pb.custom_shape}
    objects = [obj for obj in objects if obj not in shapes]
    meshes = [obj for obj in objects if obj.type == "MESH"]
    bpy.context.view_layer.update()
    setup_materials(meshes)
    frame_scene(meshes)
    if render:
        render_png(render)
    return objects


def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", type=Path)
    parser.add_argument("--render", type=Path)
    return parser.parse_args(sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else [])


if __name__ == "__main__":
    try:
        args = arguments()
        bpy.ops.wm.read_factory_settings(use_empty=True)
        import_sim(args.file, args.render)
    except Exception as error:
        print(f"Import failed: {error}", file=sys.stderr, flush=True)
        sys.exit(1)
