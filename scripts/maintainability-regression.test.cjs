const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const path=require('node:path');
const {createHash}=require('node:crypto');
const ts=require('typescript');
const postcss=require('postcss');
const {load}=require('./source-loader.cjs');
const permissions=load('src/lib/permissions.ts');
const owner={organizationId:'org',userId:'staff',fullName:'Test',role:'OWNER',roles:['OWNER'],roleAssignments:[{organizationId:'org',role:'OWNER',clinicId:null}],clinicIds:['A','B'],activeClinicId:null};
const dentist={...owner,role:'DENTIST',roles:['DENTIST'],activeClinicId:'B',roleAssignments:[{organizationId:'org',role:'DENTIST',clinicId:'B'}]};
const source=f=>fs.readFileSync(f,'utf8');
test('M5: accessible navigation is invalidated when any session scope changes',()=>{const file='src/components/suite-model.tsx',sf=ts.createSourceFile(file,source(file),99,true,ts.ScriptKind.TSX);let found=false;function walk(n){if(ts.isCallExpression(n)&&n.expression.getText(sf)==='useMemo'&&n.arguments[0]?.getText(sf).includes('accessibleViews(session)')){assert.equal(n.arguments[1].getText(sf),'[session]');found=true}ts.forEachChild(n,walk)}walk(sf);assert.ok(found);assert.equal(permissions.canAccessView(dentist,'settings'),false);assert.equal(permissions.canAccessView(owner,'settings'),true)});
test('M7: each layer imports only what it may, and nothing that needs a server',async()=>{
  const {ESLint}=await import('eslint');const eslint=new ESLint();
  const refused=async(filePath,code)=>(await eslint.lintText(code,{filePath}))[0].messages.some(m=>m.ruleId==='no-restricted-imports');
  for(const [filePath,name] of [
    ['src/shared/probe.ts','@/domains/revenue/bank-transfer'],['src/shared/probe.ts','@/modules/billing/BillingPanel'],
    ['src/domains/probe.ts','@/features/integrations/bank-transfer'],['src/domains/probe.ts','react'],
    ['src/features/probe.ts','@/workspaces/WorkspaceIcon'],['src/features/probe.ts','@/spa/api'],
    ['src/workspaces/probe.ts','@/spa/pages/PrintPages'],['src/modules/probe.ts','@/spa/api'],
    ['src/lib/probe.ts','@/spa/api'],['src/components/probe.ts','../spa/App'],
    ['src/spa/probe.ts','node:fs'],['src/modules/probe.ts','@prisma/client'],['src/spa/probe.ts','pg'],
  ])for(const code of ['import "'+name+'";','export * from "'+name+'";'])assert.ok(await refused(filePath,code),filePath+' may not import '+name);
  for(const [filePath,name] of [['src/modules/probe.ts','@/spa/actions/billing'],['src/workspaces/probe.ts','@/shared/ui'],['src/spa/probe.ts','@/modules/billing/BillingPanel'],['src/features/probe.ts','@/domains/revenue/bank-transfer']])
    assert.equal(await refused(filePath,'import "'+name+'";'),false,filePath+' may import '+name);
});
test('M12: ordered stylesheet manifest preserves the pre-refactor cascade, less the rules retired as unused',()=>{const imports=[...source('src/styles/legacy/index.css').matchAll(/@import "([^"\n]+)";/g)].map(m=>path.join('src/styles/legacy',m[1]));assert.equal(imports.length,13);const canonical=imports.flatMap(file=>postcss.parse(source(file).replace(/\r\n/g,'\n')).nodes.map(n=>n.toString())).join('\n\n');assert.equal(createHash('sha256').update(canonical).digest('hex'),'2471e69ce2f7248212298a62e7ac51764356f4a3bf114a17f65d3b48877df695');for(const file of imports)assert.ok(source(file).split('\n').length<1700,file)});
test('M12b: every class styled by the application sheets is still produced by the application',()=>{
  const walk=(dir,pattern)=>fs.readdirSync(dir,{withFileTypes:true}).flatMap(entry=>entry.isDirectory()?walk(path.join(dir,entry.name),pattern):pattern.test(entry.name)?[path.join(dir,entry.name)]:[]);
  const words=new Set(walk('src',/\.tsx?$/).map(source).join('\n').match(/[A-Za-z_][\w-]*/g));
  // Names built at run time from a status, or owned by the date picker.
  const generated=/^(rdp-.*|appointment-(requested|confirmed|arrived|in-chair|completed|no-show|cancelled)|presented|arrived|in-progress|in-chair|needs-follow-up|claim-pending|no-show)$/;
  const unused=new Set();
  for(const file of walk('src/styles',/\.css$/))postcss.parse(source(file)).walkRules(rule=>{for(const [,name] of rule.selector.matchAll(/\.([A-Za-z_][\w-]*)/g))if(!words.has(name)&&!generated.test(name))unused.add(path.basename(file)+' .'+name)});
  assert.deepEqual([...unused],[],'Remove a rule together with the last element that used it');
});
