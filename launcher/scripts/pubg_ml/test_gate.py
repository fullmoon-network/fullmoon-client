import unittest
import numpy as np
from gate import simulate, health_present, is_flat
from metrics import metrics


def sequence(classes, states=None, indices=None, health=None):
    ps=np.zeros((len(classes),4),np.float32)
    pe=np.zeros((len(classes),6),np.float32)
    for i,c in enumerate(classes):
        ps[i,2 if states is None else states[i]]=1
        pe[i,c]=1
    return simulate(ps,pe,[True]*len(classes) if health is None else health,indices=indices)


class GateTest(unittest.TestCase):
    def test_held_banner_emits_once(self):
        em,_=sequence([2]*40)
        self.assertEqual([c for _,c,_ in em],[2])

    def test_background_allows_next_banner(self):
        em,_=sequence([2]*15+[0]*12+[2]*15)
        self.assertEqual([c for _,c,_ in em],[2,2])

    def test_confirmation_blocks_single_raw_frame(self):
        em,_=sequence([0]*10+[2]+[0]*10)
        self.assertFalse(em)

    def test_lobby_loading_never_emit(self):
        for state in [0,1]:
            em,v=sequence([1]*30,[state]*30)
            self.assertFalse(em)
            self.assertFalse(any(x['gate_open'] for x in v))

    def test_dead_cannot_attribute_other_players(self):
        em,_=sequence([2]*30,[3]*30)
        self.assertFalse(em)
        em,_=sequence([4]*30,[3]*30)
        self.assertEqual([c for _,c,_ in em],[4])

    def test_flat_and_health(self):
        self.assertTrue(is_flat(np.ones(100,np.float32)))
        h=np.full((3,200,160),-1,np.float32)
        self.assertFalse(health_present(h))
        h[:,-4:,20:108]=1
        self.assertTrue(health_present(h))

    def test_indices_preserve_capture_clock(self):
        em,_=sequence([2]*3,indices=[100,105,110])
        self.assertEqual(em[0][0],105)

    def test_protocol_headshot_implies_kill_one_to_one(self):
        self.assertEqual(metrics([(4,3,.9)],[dict(frame=3,kind='kill')])['tp'],1)
        m=metrics([(4,3,.9)],[dict(frame=3,kind='kill'),dict(frame=4,kind='headshot')])
        self.assertEqual((m['tp'],m['fp'],m['fn']),(1,0,1))


if __name__=='__main__':
    unittest.main()
