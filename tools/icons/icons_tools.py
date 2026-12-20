"""The tools' option icons: transform, selection, bones, mesh and liquify."""

import math


from shapes import (U, arc_points, arrow, capsule, chevron_mark, cut, dashes, disc, frame, head, icon, knock, line,
                    loop, mirror_x, poly, pt, rbox, ring, taper, turn)


def double_arrow(a, b, w, length=4.2, half=3.2):
    mid = ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2)
    return U(arrow(mid, a, w, length, half), arrow(mid, b, w, length, half))


@icon('ScaleUniform', idea='a square frame with a two-headed arrow from corner to corner inside it')
def scale_uniform(w):
    return U(frame(3, 3, 21, 21, w, 1.4), double_arrow((7.2, 16.8), (16.8, 7.2), w, 4.0, 3.0))


@icon('ScaleFreeform', idea='a wide frame with a two-headed arrow across it')
def scale_freeform(w):
    return U(frame(2.5, 5.5, 21.5, 18.5, w, 1.4), double_arrow((6.2, 12), (17.8, 12), w, 4.0, 3.0))


@icon('ScalePerspective', idea='a frame narrowing as it goes back, a point at each corner')
def scale_perspective(w):
    corners = [(7.2, 5), (16.8, 5), (21, 19), (3, 19)]
    return knock(loop(corners, w), *[disc(x, y, 2.1) for x, y in corners], gap=0.6)


@icon('ScaleWarp', idea='a frame whose inner lines bend')
def scale_warp(w):
    out = [frame(3, 3, 21, 21, w, 1.4)]
    for x in (9, 15):
        out.append(line([(x + 1.8 * math.sin(math.pi * t), 3 + 18 * t) for t in [i / 24 for i in range(25)]], w * 0.8))
    out.append(line([(3 + 18 * t, 12 - 2.2 * math.sin(math.pi * t)) for t in [i / 24 for i in range(25)]], w * 0.8))
    return U(*out)


@icon('Pivot', idea='a thumbtack standing on its point')
def pivot(w):
    cap = rbox(7.6, 2.5, 16.4, 5.6, 1.2)
    body = poly([(9.4, 5.2), (14.6, 5.2), (15.6, 11.6), (8.4, 11.6)], 0.4)
    base = rbox(5.2, 11.6, 18.8, 14.4, 1.3)
    pin = capsule((12, 14.4), (12, 21.5), 1.4)
    return U(cap, body, base, pin)


@icon('ResetTransform', idea='an arrow curving back round to the left of a dot')
def reset_transform(w):
    track = line(arc_points(12, 12, 8.4, 40, -205, 40), w)
    tip = pt(12, 12, 8.4, -215)
    return U(track, head(tip, -215 - 90, 4.6, 3.4, 0.4), disc(12, 12, 2.2))


@icon('EnterGroup', idea='an arrow going right into an open folder')
def enter_group(w):
    shell = line([(13, 6.2), (13, 4), (16.6, 4), (18.2, 6.2), (21.5, 6.2), (21.5, 20), (9.5, 20), (9.5, 16.6)], w)
    return knock(shell, arrow((2.5, 12), (16.6, 12), w, 5.0, 3.8), gap=1.0)


@icon('MergeDown', idea='an arrow coming down onto a solid slab from a line above')
def merge_down(w):
    return U(capsule((5, 3), (19, 3), w), arrow((12, 5.6), (12, 15.2), w, 4.8, 3.8), rbox(3, 17, 21, 21.5, 1.4))


@icon('MergeAll', idea='three short arrows coming down side by side onto a solid slab')
def merge_all(w):
    arrows = [arrow((x, 3.5), (x, 14.6), w, 4.2, 3.0) for x in (5.5, 12, 18.5)]
    return U(*arrows, rbox(3, 17, 21, 21.5, 1.4))


@icon('ClearLayer', idea='a broom on the diagonal: a long handle, its fanned head sweeping at the bottom left')
def clear_layer(w):
    handle = capsule((20.5, 3.5), (11.6, 12.4), w)
    # the head: a fan widening down to the left, its bristles cut apart at the end
    head_ = poly([(12.6, 10.4), (14.4, 12.2), (9.8, 21.2), (2.8, 14.2)], 0.6)
    gaps = U(*[capsule((a, b), (a - 2.6, b + 2.6), 0.9) for a, b in ((7.6, 13.2), (9.4, 15.0), (11.2, 16.8))])
    return U(handle, cut(head_, gaps, gap=0.0))


@icon('FilterNearest', idea='a checkerboard of hard square pixels, three by three')
def filter_nearest(w):
    s = 6
    return U(*[box_(3 + i * s, 3 + j * s, s) for i in range(3) for j in range(3) if (i + j) % 2 == 0])


def box_(x, y, s):
    return rbox(x, y, x + s, y + s, 0.0)


@icon('FilterBilinear', idea='a square fading smoothly from solid at the left to faint at the right')
def filter_bilinear(w):
    whole = rbox(3, 3, 21, 21, 1.6)
    out = []
    for k in range(6):
        x0, x1 = 3 + k * 3, 3 + (k + 1) * 3
        out.append((whole.intersection(rbox(x0, 2, x1, 22, 0.0)), 1.0 - k * 0.15))
    return out


@icon('Subtract', idea='a minus, its ends round')
def subtract(w):
    return capsule((3, 12), (21, 12), w)


@icon('SelectFreehand', idea='a lasso: a dashed loop tipped to one side, a solid rope curling down from it')
def select_freehand(w):
    loop_pts = [(13.2 + 8.6 * math.cos(math.radians(a)), 8.6 + 5.8 * math.sin(math.radians(a))) for a in range(0, 360, 4)]
    ring_ = turn(dashes(loop_pts, True, 2.4, 1.7, w, cap='flat'), -14, (13.2, 8.6))
    rope = line([(6.4 - 2.6 * math.sin(math.pi * t), 13.6 + 8 * t) for t in [i / 16 for i in range(17)]], w)
    return U(ring_, rope, disc(6.4, 13.6, w * 1.0))


@icon('SelectRectangle', idea='a dashed rectangle')
def select_rectangle(w):
    return dashes([(3, 5.5), (21, 5.5), (21, 18.5), (3, 18.5)], True, 2.6, 1.8, w, cap='flat')


@icon('SelectEllipse', idea='a dashed ellipse')
def select_ellipse(w):
    return dashes(arc_points(12, 12, 9.5, 0, 359, 96, ry=7.4), True, 2.6, 1.8, w, cap='flat')


@icon('ActionCopy', idea='two sheets, the front one solid')
def action_copy(w):
    return knock(frame(3.6, 3.6, 15.4, 15.4, w, 1.4), rbox(8.6, 8.6, 21, 21, 1.6), gap=1.0)


@icon('ActionCut', idea='scissors, open, their handles down')
def action_cut(w):
    handles = U(ring(6.8, 18.0, 3.0, w), ring(17.2, 18.0, 3.0, w))
    blade_a = taper((8.8, 15.2), (17.8, 2.4), 1.5, 0.45)
    blade_b = taper((15.2, 15.2), (6.2, 2.4), 1.5, 0.45)
    return U(handles, cut(U(blade_a, blade_b), disc(12, 11.0, 0.8), gap=0.0))


@icon('ActionPaste', idea='a clipboard: its clip and two lines of writing')
def action_paste(w):
    board = rbox(4, 4.6, 20, 21.5, 1.8)
    clip = rbox(8.4, 2.4, 15.6, 6.8, 1.2)
    lines = [capsule((7.6, 11.6), (16.4, 11.6), 1.4), capsule((7.6, 15.8), (13.6, 15.8), 1.4)]
    return knock(cut(board, *lines, gap=0.0), clip, gap=0.9)


@icon('Invert', idea='a square split in two: the solid half holding an empty circle, the empty half a solid one')
def invert(w):
    outline = frame(3, 5, 21, 19, w, 1.4)
    left = cut(rbox(3, 5, 12, 19, 0.0).intersection(rbox(3, 5, 21, 19, 1.4)), disc(7.5, 12, 2.4), gap=0.0)
    return U(outline, left, disc(16.5, 12, 2.4))


@icon('SoftEdge', idea='a solid disc ringed by dots, fainter as they go out')
def soft_edge(w):
    inner = U(*[disc(*pt(12, 12, 7.0, 30 * k), 1.1) for k in range(12)])
    outer = U(*[disc(*pt(12, 12, 10.0, 22.5 * k + 11.25), 0.85) for k in range(16)])
    return [(outer, 0.4), (inner, 0.7), (disc(12, 12, 4.4), 1.0)]


@icon('ToolBack', idea='an arrow pointing left')
def tool_back(w):
    return arrow((21, 12), (3, 12), w, 6.0, 4.8)


def bone_at(a, b, r):
    """A cartoon bone from `a` to `b`: a shaft with two round knobs at each end, each knob `r`
    round."""
    deg = math.degrees(math.atan2(b[1] - a[1], b[0] - a[0]))
    knobs = []
    for end in (a, b):
        for side in (90, -90):
            knobs.append(disc(*pt(end[0], end[1], r * 0.62, deg + side), r))
    return U(capsule(a, b, r * 1.25), *knobs)


@icon('AddBone', idea='a bone and a plus')
def add_bone(w):
    plus = U(capsule((6.0, 2.4), (6.0, 9.6), w), capsule((2.4, 6.0), (9.6, 6.0), w))
    return U(bone_at((8.6, 20.4), (20.4, 8.6), 2.1), plus)


@icon('TransformBone', idea='a bone with a curved arrow turning it round its root')
def transform_bone(w):
    b = bone_at((4.4, 19.6), (14.0, 10.0), 2.0)
    track = line(arc_points(4.4, 19.6, 17.0, -78, -18, 24), w)
    tip = pt(4.4, 19.6, 17.0, -10)
    return U(b, track, head(tip, -10 + 90, 4.2, 3.2, 0.3))


@icon('BonePosition', idea='a bone with a cross of four arrows at its tip')
def bone_position(w):
    c = (16.2, 16.2)
    marks = []
    for deg in (0, 90, 180, 270):
        marks.append(capsule(c, pt(c[0], c[1], 3.4, deg), w))
        marks.append(head(pt(c[0], c[1], 5.8, deg), deg, 2.8, 2.2, 0.3))
    b = bone_at((4.4, 13.2), (13.2, 4.4), 2.0)
    return knock(b, U(*marks), gap=0.9)


@icon('BoneScale', idea='a bone with a two-headed arrow along beside it')
def bone_scale(w):
    b = bone_at((4.4, 14.4), (14.4, 4.4), 2.0)
    along = double_arrow((10.8, 21.4), (21.4, 10.8), w, 3.6, 2.8)
    return U(b, along)


@icon('BoneBinding', idea='a bone tied by a dashed line from its tip to a square')
def bone_binding(w):
    b = bone_at((3.8, 13.4), (13.4, 3.8), 2.0)
    tie = dashes([(15.4, 6.0), (17.8, 14.2)], False, 1.6, 1.4, w * 0.8)
    square = rbox(14.4, 15.2, 21.4, 22.2, 1.0)
    return U(b, tie, square)


def mesh(w):
    """A mesh: a square split by its diagonal, a round point at each corner."""
    corners = [(4, 4), (20, 4), (20, 20), (4, 20)]
    lines = U(loop(corners, w), capsule((4, 20), (20, 4), w))
    return knock(lines, *[disc(x, y, 2.4) for x, y in corners], gap=0.6)


@icon('MeshAdd', idea='the mesh with a plus at its lower right')
def mesh_add(w):
    plus = U(capsule((18.6, 13.2), (18.6, 23.4), w * 1.1), capsule((13.5, 18.3), (23.7, 18.3), w * 1.1))
    return knock(mesh(w), plus, gap=1.2)


@icon('MeshCut', idea='the mesh with a cross at its lower right')
def mesh_cut(w):
    x = U(capsule((14.6, 14.3), (22.4, 22.1), w * 1.1), capsule((22.4, 14.3), (14.6, 22.1), w * 1.1))
    return knock(mesh(w), x, gap=1.2)


@icon('MeshTransform', idea='the mesh with a cross of four arrows at its lower right')
def mesh_transform(w):
    c = (18.4, 18.2)
    marks = []
    for deg in (0, 90, 180, 270):
        marks.append(capsule(c, pt(c[0], c[1], 3.2, deg), w))
        marks.append(head(pt(c[0], c[1], 5.4, deg), deg, 2.6, 2.1, 0.3))
    return knock(mesh(w), U(*marks), gap=1.2)


@icon('MeshSmudge', idea='the mesh with a smear at its lower right: a blob drawn out into three tapering streaks')
def mesh_smudge(w):
    c = (20.8, 15.0)
    smear = [disc(c[0], c[1], 2.9)]
    for off, length, r0 in ((-1.9, 6.0, 0.95), (0.0, 8.2, 1.15), (1.9, 6.6, 0.95)):
        a = pt(c[0], c[1], off, 45)
        b = pt(a[0], a[1], length, 135)
        smear.append(taper(a, b, r0, 0.45))
    # (the corner under the smear left out: what would show of it reads as a second blob)
    return knock(cut(mesh(w), disc(20, 20, 3.0)), U(*smear), gap=1.2)


@icon('Liquify', idea='a block melting, three drips running off it')
def liquify(w):
    block = rbox(3, 3, 21, 11, 1.8)
    drips = [capsule((6.8, 9), (6.8, 16.6), 3.0), capsule((12.4, 9), (12.4, 20.6), 3.0), capsule((17.6, 9), (17.6, 14.2), 3.0)]
    return U(block, *drips)


@icon('LiquifyPush', idea='an arrow pushing right, waves trailing behind it')
def liquify_push(w):
    waves = [line([(2.5 + 7 * t, y + 1.2 * math.sin(2 * math.pi * t)) for t in [i / 20 for i in range(21)]], w * 0.8)
             for y in (7, 17)]
    return U(arrow((6, 12), (21.5, 12), w, 5.4, 4.2), *waves)


def spiral(clockwise, w):
    pts = []
    turns = 1.35
    for i in range(80):
        t = i / 79
        a = 2 * math.pi * turns * t
        r = 1.2 + 7.8 * t
        pts.append((12 + r * math.cos(a), 12 + r * math.sin(a)))
    end, before = pts[-1], pts[-3]
    deg = math.degrees(math.atan2(end[1] - before[1], end[0] - before[0]))
    tip = pt(end[0], end[1], 2.4, deg)
    shape = U(line(pts, w), head(tip, deg, 4.4, 3.2, 0.3))
    return shape if clockwise else mirror_x(shape)


@icon('LiquifyTwirlRight', idea='a spiral winding out clockwise to an arrow head')
def twirl_right(w):
    return spiral(True, w)


@icon('LiquifyTwirlLeft', idea='a spiral winding out anticlockwise to an arrow head')
def twirl_left(w):
    return spiral(False, w)


@icon('LiquifyPinch', 'LiquifyExpand', idea={'LiquifyPinch': 'four chevrons pointing in at a dot',
                                             'LiquifyExpand': 'four chevrons pointing out from a dot'})
def burst(w, name):
    out = [disc(12, 12, 2.2)]
    for deg in (0, 90, 180, 270):
        if name == 'LiquifyPinch':
            out.append(chevron_mark(*pt(12, 12, 5.2, deg), 4.0, deg + 180, w))
        else:
            out.append(chevron_mark(*pt(12, 12, 9.2, deg), 4.0, deg, w))
    return U(*out)


@icon('LiquifyReconstruct', idea='a wavy line set straight: the wave, an arrow down, the straight line')
def liquify_reconstruct(w):
    wave = line([(3 + 18 * t, 4.5 + 2.0 * math.sin(2 * math.pi * 1.5 * t)) for t in [i / 40 for i in range(41)]], w)
    return U(wave, arrow((12, 9.2), (12, 16.4), w, 4.2, 3.2), capsule((3, 20.4), (21, 20.4), w))


@icon('EditShape', idea='a line with a ring to grab at each end')
def edit_shape(w):
    a, b = (4.5, 19.5), (19.5, 4.5)
    rings = [ring(*a, 3.0, w), ring(*b, 3.0, w)]
    # the line runs between the rings, stopping short of them
    d = 3.0 + w / 2 + 1.2
    k = d / math.hypot(b[0] - a[0], b[1] - a[1])
    start = (a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k)
    end = (b[0] - (b[0] - a[0]) * k, b[1] - (b[1] - a[1]) * k)
    return U(*rings, capsule(start, end, w))
