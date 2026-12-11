import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const raiz = resolve(import.meta.dir, '..');

function majorMinor(version: string): string {
  const m = version.match(/^(\d+)\.(\d+)\.\d+/);
  if (!m) throw new Error(`Versión no reconocida: ${version}`);
  return `${m[1]}.${m[2]}`;
}

function versionDelCrate(lock: string, nombre: string): string {
  const m = lock.match(new RegExp(`name = "${nombre}"\\nversion = "([^"]+)"`));
  if (!m) throw new Error(`Crate ${nombre} ausente de Cargo.lock`);
  return m[1];
}

// Versión RESUELTA en bun.lock (no el rango de package.json): la entrada
// `"<paquete>": ["<paquete>@x.y.z", ...]` de la sección de paquetes.
function versionResueltaNpm(lock: string, paquete: string): string {
  const escapado = paquete.replace(/[.*+?^${}()|[\]\\/]/g, '\\$&');
  const m = lock.match(new RegExp(`"${escapado}": \\["${escapado}@([^"]+)"`));
  if (!m) throw new Error(`Paquete ${paquete} ausente de bun.lock`);
  return m[1];
}

describe('paquetes de Tauri: npm y crate coinciden en major.minor', () => {
  test('@tauri-apps/plugin-dialog resuelto y tauri-plugin-dialog comparten major.minor (el CLI de Tauri corta el build si no)', () => {
    const bunLock = readFileSync(resolve(raiz, 'bun.lock'), 'utf8');
    const cargoLock = readFileSync(resolve(raiz, 'src-tauri/Cargo.lock'), 'utf8');

    const npm = versionResueltaNpm(bunLock, '@tauri-apps/plugin-dialog');
    const crate = versionDelCrate(cargoLock, 'tauri-plugin-dialog');

    expect(majorMinor(npm)).toBe(majorMinor(crate));
  });
});
