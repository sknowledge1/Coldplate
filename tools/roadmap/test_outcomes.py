import unittest

from outcomes import describe


class UserOutcomes(unittest.TestCase):
    def test_product_and_goal_for_same_feature_on_different_models(self):
        fan = dict(kind="feature", area="Fan control", title="Fan", hardware="unknown")
        octo, benefit = describe(dict(fan, product="OCTO"))
        quadro, other = describe(dict(fan, product="QUADRO"))
        self.assertEqual(octo, "OCTO · Fan control")
        self.assertEqual(quadro, "QUADRO · Fan control")
        self.assertEqual(other, benefit)
        self.assertIn("noise", benefit)

    def test_research_names_the_goal_without_claiming_delivery(self):
        for subject, goal in (
                ("Check aquabus ownership", "adjust"),
                ("Verify Windows backup formats", "incompatible"),
                ("Verify controller priority", "effect"),
                ("Verify pump limits", "sensor"),
                ("Expose LEAKSHIELD warnings", "leak warning"),
                ("Identify display options", "sensor inputs"),
                ("Confirm two-point thresholds", "fan switches on"),
                ("Resolve ineffective speed control on firmware 2104", "fan")):
            with self.subTest(subject=subject):
                task = dict(kind="plan", title=subject + ".", hardware="unknown")
                title, benefit = describe(task)
                self.assertNotEqual(title, subject)
                self.assertIn(goal, benefit)
                self.assertEqual((title, benefit), describe(dict(task, phase="observed")))
                self.assertNotIn("verified", benefit.lower())

    def test_supplied_benefit_overrides_a_default(self):
        task = dict(kind="plan", title="Share one writer per controller.", benefit="  Avoid\nconflicting saves.  ")
        self.assertEqual(describe(task)[1], "Avoid conflicting saves.")
        self.assertIn("two apps", describe(dict(task, benefit=" "))[1])

    def test_fallbacks_retain_the_known_subject(self):
        self.assertEqual(describe({"title": "Check\nnew controls."})[0], "Check new controls")
        self.assertEqual(describe({"area": "New panel", "product": "OCTO"})[0], "OCTO · New panel")
        self.assertEqual(describe({"title": "First " * 32})[0][-1], "…")
        self.assertEqual(describe({"title": "A" * 80})[0], "A" * 75 + "…")
        newer = "Resolve ineffective speed control on firmware 2105"
        self.assertEqual(describe({"kind": "plan", "title": newer})[0], newer)
        self.assertTrue(all(describe({})))
        self.assertTrue(all(describe({"title": None, "benefit": None})))
