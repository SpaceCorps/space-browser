"""Exercise the actual checked-in jq publication and environment predicates on synthetic ledgers."""
import json,re,shutil,subprocess,tempfile,unittest
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
WORKFLOW=(ROOT/'.github/workflows/android-release.yml').read_text(encoding='utf-8')
JQ=shutil.which('jq')

@unittest.skipUnless(JQ,'jq required for workflow predicate tests')
class GuardTests(unittest.TestCase):
    def evaluate(self, expr, data, *args):
        p=subprocess.run([JQ,'-e',*args,expr],input=json.dumps(data),text=True,capture_output=True)
        self.assertIn(p.returncode,(0,1),p.stderr)
        return p.returncode==0
    def test_existing_asset_ledger(self):
        before_expr,after_expr=re.findall(r"'((?:def ledger:)[^']+)' release-(?:now|after)\.json",WORKFLOW)
        base={'id':1,'tag_name':'v0.1.2','draft':False,'prerelease':True,'assets':[{'id':2,'name':'Windows.exe','digest':'sha256:abc','size':7,'state':'uploaded','download_count':3}]}
        file='space-browser-v0.1.2-android.apk'
        with tempfile.TemporaryDirectory() as tmp:
            record=Path(tmp)/'before.json';record.write_text(json.dumps(base),encoding='utf-8')
            args=['--slurpfile','before',str(record),'--arg','tag','v0.1.2','--arg','file',file]
            self.assertTrue(self.evaluate(before_expr,base,*args))
            current=json.loads(json.dumps(base));current['assets'][0]['download_count']=4
            self.assertTrue(self.evaluate(before_expr,current,*args))
            current['assets'] += [{'id':3,'name':file,'digest':'sha256:def','size':10,'state':'uploaded'},{'id':4,'name':file+'.sha256','digest':'sha256:efg','size':10,'state':'uploaded'}]
            self.assertFalse(self.evaluate(before_expr,current,*args))
            self.assertTrue(self.evaluate(after_expr,current,*args))
            current['assets'][0]['digest']='sha256:tampered'
            self.assertFalse(self.evaluate(after_expr,current,*args))
    def test_environment_fails_closed(self):
        expr=re.search(r"jq -e '(\.name==\"android-release\"[^']+)'",WORKFLOW)[1]
        env={'name':'android-release','can_admins_bypass':False,'deployment_branch_policy':{'custom_branch_policies':True,'protected_branches':False},'protection_rules':[{'type':'required_reviewers','reviewers':[{'type':'User'}]}]}
        self.assertTrue(self.evaluate(expr,env))
        for mutation in ('can_admins_bypass','protection_rules','deployment_branch_policy'):
            bad=json.loads(json.dumps(env));bad.pop(mutation)
            self.assertFalse(self.evaluate(expr,bad))
        policy_expr=re.search(r"jq -e '(\.total_count==1 and \.branch_policies[^']+)'",WORKFLOW)[1]
        self.assertTrue(self.evaluate(policy_expr,{'total_count':1,'branch_policies':[{'type':'tag','name':'v*'}]}))
        self.assertFalse(self.evaluate(policy_expr,{'total_count':1,'branch_policies':[{'type':'branch','name':'v*'}]}))
        self.assertFalse(self.evaluate(policy_expr,{'total_count':2,'branch_policies':[{'type':'tag','name':'v*'},{'type':'branch','name':'main'}]}))
if __name__=='__main__':unittest.main()
