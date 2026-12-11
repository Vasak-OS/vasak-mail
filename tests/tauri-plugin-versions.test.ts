import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const raiz = resolve(import.meta.dir, '..');

function minorDelRango(rango: string): string {
  const m = rango.match(/(\d+)\.(\d+)\.\d+/);
  if (!m) throw new Error(`Rango no reconocido: ${rango}`);
  return `${m[1]}.${m[2]}`;
}

function versionDelCrate(lock: string, nombre: string): string {
  const m = lock.match(new RegExp(`name = "${nombre}"\\nversion = "([^"]+)"`));
  if (!m) throw new Error(`Crate ${nombre} ausente de Cargo.lock`);
  return m[1];
}

describe('paquetes de Tauri: npm y crate coinciden en major.minor', () => {
  test('@tauri-apps/plugin-dialog y tauri-plugin-dialog comparten major.minor (el CLI de Tauri corta el build si no)', () => {
    const pkg = JSON.parse(readFileSync(resolve(raiz, 'package.json'), 'utf8'));
    const lock = readFileSync(resolve(raiz, 'src-tauri/Cargo.lock'), 'utf8');

    const rango: string = pkg.dependencies['@tauri-apps/plugin-dialog'];
    const crate = versionDelCrate(lock, 'tauri-plugin-dialog');

    expect(minorDelRango(rango)).toBe(minorDelRango(crate));
  });
});
