import {readFileSync,readdirSync,statSync} from 'node:fs';
import {join} from 'node:path';
import assert from 'node:assert/strict';
import ts from 'typescript';
const source=file=>readFileSync(file,'utf8');
for(const file of ['src/components/DentalSuite.tsx','src/modules/billing/BillingPanel.tsx','src/modules/journey/PatientJourneyPanel.tsx','src/modules/settings/SettingsPanel.tsx'])assert.ok(source(file).split('\n').length<=20,`${file}: compose the model and view instead of growing a controller`);
for(const file of ['src/components/suite-model.tsx','src/modules/billing/billing-model.tsx','src/modules/journey/journey-model.tsx','src/modules/settings/settings-model.tsx']){assert.ok(source(file).split('\n').length<=800,`${file}: extract the next responsibility`);assert.doesNotMatch(source(file),/=>\s*\{\s*\}/,`${file}: empty workflow callback`)}
const lines=file=>source(file).split('\n').length;
for(const file of ['staff/StaffPayrollPanel','pharmacy/PharmacyPanel','inventory/InventoryPanel','services/ServicesPanel'])assert.ok(lines(`src/modules/${file}.tsx`)<=130,`${file}: put the next section in its own file`);
for(const dir of ['staff','pharmacy','inventory','services','settings','schedule'])for(const name of readdirSync(`src/modules/${dir}`))assert.ok(lines(`src/modules/${dir}/${name}`)<=830,`${dir}/${name}: split the file before it grows again`);
const functionBodies=new Map();
const canonical=new Map(['patientCodeFor','patientClassCodeFor','stableNumberFromText','serviceProgressPercent','serviceProgressIsCancelled','serviceProgressLabelFromPercent','normalizeSearchText'].map(name=>[name,[]]));
function walk(dir){for(const name of readdirSync(dir)){const file=join(dir,name);if(statSync(file).isDirectory()){walk(file);continue}if(!/\.tsx?$/.test(file))continue;const text=source(file),sf=ts.createSourceFile(file,text,99,true,name.endsWith('tsx')?ts.ScriptKind.TSX:ts.ScriptKind.TS);function inspect(node){if(ts.isFunctionLike(node)&&node.body&&ts.isBlock(node.body)){const scanner=ts.createScanner(99,true,ts.LanguageVariant.Standard,node.body.getText(sf));const tokens=[];while(scanner.scan()!==ts.SyntaxKind.EndOfFileToken)tokens.push(scanner.getTokenText());if(tokens.length>=45){const key=tokens.join("\u001f"),previous=functionBodies.get(key);assert.equal(previous,undefined,`Duplicated function body: ${file} and ${previous}; use the owning shared helper`);functionBodies.set(key,file)}}if(ts.isFunctionDeclaration(node)&&canonical.has(node.name?.text))canonical.get(node.name.text).push(file);ts.forEachChild(node,inspect)}inspect(sf);}}
walk('src');for(const [name,files]of canonical)assert.equal(files.length,1,`${name}: canonical helper duplicated at ${files.join(', ')}`);
assert.equal(JSON.parse(source('tsconfig.json')).compilerOptions.noUnusedLocals,true);assert.equal(JSON.parse(source('tsconfig.json')).compilerOptions.noUnusedParameters,true);
console.log('Maintainability budgets passed: bounded composers and models, unique shared helpers, no empty workflow callbacks, unused-code compiler gates.');
