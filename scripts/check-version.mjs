import { readFileSync } from 'node:fs';

const read = (file) => readFileSync(new URL(`../${file}`, import.meta.url), 'utf8');
const json = (file) => JSON.parse(read(file));
const version = json('package.json').version;
const lock = json('package-lock.json');
const cargoPackage = read('src-tauri/Cargo.toml').split(/^\[/m)[1];
const cargoLockEntry = read('src-tauri/Cargo.lock').split('[[package]]')
  .find((entry) => /^name = "spitit-v3"$/m.test(entry));
const cargoVersion = (entry) => entry?.match(/^version = "([^"]+)"$/m)?.[1];
const entries = {
  'package-lock.json': lock.version,
  'package-lock.json (root package)': lock.packages[''].version,
  'src-tauri/tauri.conf.json': json('src-tauri/tauri.conf.json').version,
  'src-tauri/Cargo.toml': cargoVersion(cargoPackage),
  'src-tauri/Cargo.lock': cargoVersion(cargoLockEntry),
};
if (process.argv[2]) entries['Release tag'] = process.argv[2].replace(/^v/, '');
if (!/^[1-9]\d*\.\d+\.\d+$/.test(version) || version.split('.').some((n) => Number(n) > 65535)) {
  throw new Error(`Invalid Windows version: ${version}`);
}
for (const [file, actual] of Object.entries(entries)) {
  if (actual !== version) throw new Error(`${file} has ${actual}, expected ${version} from package.json`);
}
console.log(version);
