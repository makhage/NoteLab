import unittest
from prepare import sanitize,select_groups
from evaluate import evidence_scores
class PlumbingTests(unittest.TestCase):
    def row(self,answerable=True):
        return {"id":"2hop__fixture","question":"Where is the source?","answerable":answerable,
          "answer":"SECRET GOLD","answer_aliases":["OTHER SECRET"],"question_decomposition":[{"answer":"DECOMP SECRET"}],
          "paragraphs":[{"idx":7,"title":"Source Note","paragraph_text":"Ordinary source text.","is_supporting":answerable}]}
    def test_gold_separation(self):
        import json
        public,gold=sanitize([self.row()],123)
        self.assertNotIn("SECRET",json.dumps(public))
        self.assertEqual(set(public[0]),{"case_id","question","documents"})
        self.assertEqual(set(public[0]["documents"][0]),{"id","title","text"})
        self.assertEqual(gold[0]["source_indices"],{"doc-000":7})
    def test_gold_mutation_cannot_change_public_input(self):
        row=self.row();before,_=sanitize([row],1)
        row["answer"]="OTHER";row["paragraphs"][0]["is_supporting"]=False
        after,_=sanitize([row],1);self.assertEqual(before,after)
    def test_pair_sampling_retains_both_variants(self):
        rows=select_groups({"2hop__fixture":[self.row(),self.row(False)]},1,123)
        self.assertEqual([r["answerable"] for r in rows],[False,True])
    def test_incomplete_pair_rejected(self):
        with self.assertRaises(ValueError):select_groups({"2hop__fixture":[self.row()]},1,123)
    def test_metrics_do_not_confuse_precision_and_recall(self):
        m=evidence_scores(["a","c"],["a","b"])
        self.assertEqual(m,{"precision":0.5,"recall":0.5,"f1":0.5,"all_support":0.0})
        self.assertIsNone(evidence_scores([],[])["recall"])
if __name__=="__main__":unittest.main()
