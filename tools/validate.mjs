#!/usr/bin/env node
// Khronos glTF validator: node tools/validate.mjs FILE.glb -> JSON summary.
import { readFile } from 'node:fs/promises';
import validator from 'gltf-validator';
const bytes = new Uint8Array(await readFile(process.argv[2]));
const r = await validator.validateBytes(bytes, { uri: process.argv[2], maxIssues: 200 });
const i = r.issues;
console.log(JSON.stringify({
  validator: r.validatorVersion, errors: i.numErrors, warnings: i.numWarnings, infos: i.numInfos,
  messages: i.messages.filter((m) => m.severity <= 1).map((m) => `${m.severity === 0 ? 'error' : 'warning'} ${m.code} ${m.pointer || ''}: ${m.message}`),
}));
