"""python3 -m unittest discover -s rust-core/crates/vimmer-media/scripts/avatar  (needs numpy only)"""
import math
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import numpy as np  # noqa: E402
import avatar_math as am  # noqa: E402


def rot_x(deg):
    a = math.radians(deg)
    return np.array([[1, 0, 0], [0, math.cos(a), -math.sin(a)], [0, math.sin(a), math.cos(a)]])


class SquareFrame(unittest.TestCase):
    def test_centered_below_face(self):
        x0, y0, side = am.square_frame((400, 200, 600, 450), 1000, 1000, scale=2.4, down=0.12)
        self.assertEqual(side, 600)
        self.assertEqual(x0 + side // 2, 500)
        self.assertGreater(y0 + side / 2, 325)  # centre is below the face centre

    def test_crop_padded_pads_outside(self):
        img = np.arange(4 * 4 * 3, dtype=np.uint8).reshape(4, 4, 3)
        out = am.crop_padded(img, -2, -1, 6)
        self.assertEqual(out.shape, (6, 6, 3))
        self.assertTrue((out[2, 3] == img[1, 1]).all())  # inside the photo: untouched

    def test_crop_inside_is_exact(self):
        img = np.arange(8 * 8 * 3, dtype=np.uint8).reshape(8, 8, 3)
        self.assertTrue((am.crop_padded(img, 1, 2, 4) == img[2:6, 1:5]).all())

    def test_padding_is_soft_not_streaked(self):
        # a photo whose bottom row has a hard vertical edge: the made-up rows below must blur it
        img = np.zeros((100, 100, 3), dtype=np.uint8)
        img[:, 50:] = 255
        out = am.crop_padded(img, 0, 0, 200).astype(int)
        self.assertTrue((out[:90, :90] == np.pad(img, ((0, 0), (0, 0), (0, 0)))[:90, :90]).all())
        far = out[190, :100, 0]
        self.assertLess(np.abs(np.diff(far)).max(), 60)  # no hard step far from the photo

    def test_visible_square(self):
        # the photo covers the frame: show the whole frame
        self.assertEqual(am.visible_square((400, 300, 600, 500), 1000, 1000, (260, 220, 480)), (260, 220, 480))
        # portrait photo cut at the shoulders (600x900, frame 950 wide): a 600 square of real pixels
        box = (122, 215, 461, 611)
        frame = am.square_frame(box, 600, 900)
        vx, vy, side = am.visible_square(box, 600, 900, frame)
        self.assertEqual((vx, side), (0, 600))
        self.assertTrue(0 <= vy and vy + side <= 900)
        self.assertTrue(vy < 215 and vy + side >= 611 + 0.08 * side)  # forehead to chin, with room
        # a photo that is nearly all face keeps at least 60 % of the frame
        frame = am.square_frame((10, 10, 190, 190), 200, 200)
        vx, vy, side = am.visible_square((10, 10, 190, 190), 200, 200, frame)
        self.assertEqual(side, int(np.ceil(0.6 * frame[2])))
        self.assertTrue(frame[0] <= vx and vx + side <= frame[0] + frame[2])


class PauseGate(unittest.TestCase):
    def test_gate_marks_long_pauses_only(self):
        sr, fps = 16000, 25
        hop = sr // fps
        x = np.ones(50 * hop) * 0.3
        x[10 * hop:20 * hop] = 0.0   # a 10-frame pause
        x[30 * hop:32 * hop] = 0.0   # 2 frames: too short to count
        g = am.pause_gate(x, sr, fps, 50)
        self.assertEqual(g.shape, (50,))
        self.assertTrue((g[13:17] == 1.0).all())
        self.assertTrue(0 < g[10] < 1 and 0 < g[19] < 1)  # ramps at both ends
        self.assertTrue((g[:7] == 0).all() and (g[23:] == 0).all())

    def test_gate_of_silence_and_of_steady_sound(self):
        self.assertTrue((am.pause_gate(np.zeros(16000), 16000, 25, 25) == 1).all())
        self.assertTrue((am.pause_gate(np.ones(16000), 16000, 25, 25) == 0).all())


class PoseRefs(unittest.TestCase):
    def test_moving_mean_edges_and_full(self):
        v = np.arange(10, dtype=float)
        self.assertTrue(np.allclose(am.moving_mean(v, 0), 4.5))
        m = am.moving_mean(v, 3)
        self.assertAlmostEqual(m[0], 0.5)
        self.assertAlmostEqual(m[5], 5.0)

    def test_frame0_is_upstream(self):
        rots = np.stack([rot_x(d) for d in (5, 10, 15)])
        r, t, s = am.pose_refs(rots, np.zeros((3, 3)), np.ones(3), "frame0")
        self.assertTrue(np.allclose(r, rot_x(5)))

    def test_window_removes_slow_drift(self):
        # pitch drifts 0 -> 30 deg over 1000 frames plus a fast 3 deg nod
        n = 1000
        pitch = np.linspace(0, 30, n) + 3 * np.sin(np.arange(n) / 5.0)
        rots = np.stack([rot_x(p) for p in pitch])
        r_ref, _, _ = am.pose_refs(rots, np.zeros((n, 3)), np.ones(n), "window", 200)
        rel = am.pitch_deg(np.einsum("nij,nkj->nik", rots, r_ref))
        self.assertLess(np.abs(rel[100:-100]).max(), 5.0)          # drift gone
        self.assertGreater(np.abs(rel[100:-100]).max(), 2.0)       # nod kept
        r0, _, _ = am.pose_refs(rots, np.zeros((n, 3)), np.ones(n), "frame0")
        rel0 = am.pitch_deg(np.einsum("nij,nkj->nik", rots, r0))
        self.assertGreater(np.abs(rel0).max(), 25.0)               # upstream drifts

    def test_refs_are_rotations(self):
        rots = np.stack([rot_x(d) for d in np.linspace(-20, 20, 50)])
        r, _, _ = am.pose_refs(rots, np.zeros((50, 3)), np.ones(50), "mean")
        self.assertTrue(np.allclose(r[0] @ r[0].T, np.eye(3), atol=1e-9))


class Smoothing(unittest.TestCase):
    def test_removes_jitter_keeps_slow_motion_and_constants(self):
        n = 200
        rng = np.random.default_rng(0)
        slow = np.sin(np.arange(n) / 15.0)
        noisy = slow + rng.normal(0, 0.1, n)
        sm = am.gaussian_smooth(noisy, 1.5)
        self.assertLess(np.abs(np.diff(sm)).mean(), 0.5 * np.abs(np.diff(noisy)).mean())
        self.assertLess(np.abs(sm - slow)[5:-5].max(), 0.15)
        self.assertTrue(np.allclose(am.gaussian_smooth(np.full((10, 3), 2.0), 2.0), 2.0))

    def test_zero_sigma_and_shape(self):
        v = np.arange(12, dtype=float).reshape(4, 3)
        self.assertTrue(np.allclose(am.gaussian_smooth(v, 0), v))
        self.assertEqual(am.gaussian_smooth(np.ones((5, 2, 3)), 1.0).shape, (5, 2, 3))


class Blinks(unittest.TestCase):
    def test_blinks_are_spaced_short_and_reproducible(self):
        fps, n = 25, 25 * 60
        b = am.blink_curve(n, fps, seed=3)
        self.assertTrue(((b >= 0) & (b <= 1)).all())
        closed = b > 0.5
        starts = np.flatnonzero(closed[1:] & ~closed[:-1])
        self.assertTrue(10 <= len(starts) <= 25)            # one every 2.5-5.5 s
        self.assertGreaterEqual(np.diff(starts).min(), 2.5 * fps - 2)
        self.assertLess(closed.mean(), 0.1)                  # eyes mostly open
        self.assertTrue(np.array_equal(b, am.blink_curve(n, fps, seed=3)))


class VideoSource(unittest.TestCase):
    def test_pingpong_has_no_jumps(self):
        seq = [am.pingpong(i, 5) for i in range(20)]
        self.assertEqual(seq[:10], [0, 1, 2, 3, 4, 3, 2, 1, 0, 1])
        self.assertTrue(all(abs(a - b) == 1 for a, b in zip(seq, seq[1:])))
        self.assertEqual(am.pingpong(7, 1), 0)

    def test_square_stays_inside_the_video(self):
        boxes = np.array([[900, 300, 1100, 560]] * 3, dtype=float)
        x, y, s = am.video_square(boxes, 1920, 1080)
        self.assertTrue(0 <= x and 0 <= y and x + s <= 1920 and y + s <= 1080)
        self.assertTrue(x < 900 and x + s > 1100 and y < 300)   # the face is inside
        x, y, s = am.video_square(np.array([[50, 100, 450, 600]], float), 720, 1280)  # face at the edge
        self.assertTrue(s <= 720 and x == 0)

    def test_musetalk_box_puts_the_nose_in_the_middle(self):
        mesh = np.zeros((478, 2))
        mesh[:, 0] = 100
        mesh[list(am.MP_FACE_OVAL), 0] = np.linspace(80, 220, len(am.MP_FACE_OVAL))
        mesh[am.MP_NOSE_MID] = [150, 200]
        mesh[am.MP_CHIN] = [150, 280]
        x1, y1, x2, y2 = am.musetalk_box(mesh, margin=0)
        self.assertEqual((x1, x2, y1, y2), (80, 220, 120, 280))

    def test_fill_gaps(self):
        b = np.array([[np.nan] * 4, [1, 2, 3, 4], [np.nan] * 4, [np.nan] * 4, [5, 6, 7, 8]])
        f = am.fill_gaps(b)
        self.assertTrue(np.allclose(f[0], [1, 2, 3, 4]) and np.allclose(f[3], [5, 6, 7, 8]))
        self.assertIsNone(am.fill_gaps(np.full((2, 4), np.nan)))


if __name__ == "__main__":
    unittest.main()
