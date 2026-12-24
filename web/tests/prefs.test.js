import test from 'node:test';
import assert from 'node:assert/strict';
import { AuthPreferences, buildCredentialsPayload } from '../js/prefs.js';

function createFixture({
  rememberedEmail = null,
  files = {},
  chooseResult = 'recordada.epk',
  chooseCancel = false,
  chooseError = null,
  unlockFileResult = 'ok',
  unlockFileError = 'El archivo no contiene una clave válida para esta cuenta.',
  forgetError = null,
  loadFileError = null,
  manualKey = 'clave-manual-correcta',
} = {}) {
  const calls = [];
  const state = {
    session: null,
    unlocked: false,
    rememberedEmail,
    files: new Map(Object.entries(files)),
    manualKey,
  };
  const config = {
    chooseResult,
    chooseCancel,
    chooseError,
    unlockFileResult,
    unlockFileError,
    forgetError,
    loadFileError,
  };
  const bridge = {
    async call(action, payload = {}) {
      calls.push({ action, payload });
      switch (action) {
        case 'remembered_email':
          return { email: state.rememberedEmail };
        case 'recovery_file':
          if (config.loadFileError) throw new Error(config.loadFileError);
          return { name: state.session ? state.files.get(state.session) || null : null };
        case 'choose_recovery_file':
          if (!state.session) throw new Error('Iniciá sesión para continuar.');
          if (config.chooseError) throw new Error(config.chooseError);
          if (config.chooseCancel) return { name: null };
          state.files.set(state.session, config.chooseResult);
          return { name: config.chooseResult };
        case 'unlock_recovery_file':
          if (config.unlockFileResult !== 'ok') throw new Error(config.unlockFileError);
          if (!state.session || !state.files.get(state.session)) {
            throw new Error('No hay un archivo recordado para esta cuenta.');
          }
          state.unlocked = true;
          return {};
        case 'forget_recovery_file':
          if (config.forgetError) throw new Error(config.forgetError);
          if (state.session) state.files.delete(state.session);
          return {};
        case 'unlock':
          if (payload.recoveryKey !== state.manualKey) throw new Error('Código incorrecto.');
          state.unlocked = true;
          return {};
        case 'sign_in':
          state.session = payload.email;
          state.unlocked = false;
          state.rememberedEmail = payload.rememberEmail ? payload.email : null;
          return {};
        case 'sign_out':
          state.session = null;
          state.unlocked = false;
          return {};
        default:
          throw new Error(`Fixture no implementa ${action}`);
      }
    },
  };
  return { bridge, calls, state, config };
}

test('every launch loads a remembered email for prefill without signing in or storing passwords', async () => {
  const fixture = createFixture({ rememberedEmail: 'persona@ejemplo.invalid' });
  const prefs = new AuthPreferences({ bridge: fixture.bridge });
  const email = await prefs.loadRememberedEmail();
  assert.equal(email, 'persona@ejemplo.invalid');
  assert.equal(prefs.getRememberedEmailState().rememberedEmail, 'persona@ejemplo.invalid');
  assert.deepEqual(
    fixture.calls.map((call) => call.action),
    ['remembered_email'],
  );
  assert.equal(fixture.state.unlocked, false);
  assert.equal(fixture.state.session, null);

  const payload = buildCredentialsPayload(' persona@ejemplo.invalid ', 'secreto-de-prueba', true);
  assert.deepEqual(payload, {
    email: 'persona@ejemplo.invalid',
    password: 'secreto-de-prueba',
    rememberEmail: true,
  });
  assert.doesNotMatch(JSON.stringify(prefs.getRememberedEmailState()), /secreto-de-prueba/);
  assert.doesNotMatch(JSON.stringify(prefs.getRecoveryState()), /secreto-de-prueba/);
});

test('remembered email opt-in is explicit and clearing it is honored by the fixture', async () => {
  const fixture = createFixture();
  const prefs = new AuthPreferences({ bridge: fixture.bridge });
  assert.equal(await prefs.loadRememberedEmail(), '');

  await fixture.bridge.call('sign_in', buildCredentialsPayload('a@ejemplo.invalid', 'pw', true));
  assert.equal(await prefs.loadRememberedEmail(), 'a@ejemplo.invalid');
  await fixture.bridge.call('sign_out', {});
  assert.equal(await prefs.loadRememberedEmail(), 'a@ejemplo.invalid');

  await fixture.bridge.call('sign_in', buildCredentialsPayload('a@ejemplo.invalid', 'pw', false));
  assert.equal(await prefs.loadRememberedEmail(), '');
});

test('choosing a recovery file requires explicit opt-in and never auto-unlocks', async () => {
  const fixture = createFixture({ files: {} });
  fixture.state.session = 'persona@ejemplo.invalid';
  const prefs = new AuthPreferences({ bridge: fixture.bridge });
  await prefs.loadRecoveryFile(fixture.state.session);
  fixture.calls.length = 0;

  const refused = await prefs.chooseRecoveryFile();
  assert.deepEqual(refused, { ok: false, reason: 'opt_in_required' });
  assert.deepEqual(fixture.calls, []);

  prefs.setOptIn(true);
  const chosen = await prefs.chooseRecoveryFile();
  assert.equal(chosen.ok, true);
  assert.equal(chosen.name, 'recordada.epk');
  assert.equal(prefs.getRecoveryState().recoveryFileName, 'recordada.epk');
  assert.deepEqual(
    fixture.calls.map((call) => call.action),
    ['choose_recovery_file'],
  );
  assert.equal(fixture.state.unlocked, false, 'selection must not unlock automatically');
});

test('cancel keeps the previously remembered file and isolated accounts do not leak files', async () => {
  const fixture = createFixture({
    files: {
      'ana@ejemplo.invalid': 'ana.epk',
      'bea@ejemplo.invalid': 'bea.epk',
    },
    chooseCancel: true,
  });
  const prefs = new AuthPreferences({ bridge: fixture.bridge });

  fixture.state.session = 'ana@ejemplo.invalid';
  await prefs.loadRecoveryFile(fixture.state.session);
  assert.equal(prefs.getRecoveryState().recoveryFileName, 'ana.epk');

  prefs.setOptIn(true);
  const cancelled = await prefs.chooseRecoveryFile();
  assert.equal(cancelled.ok, true);
  assert.equal(cancelled.cancelled, true);
  assert.equal(prefs.getRecoveryState().recoveryFileName, 'ana.epk');

  fixture.state.session = 'bea@ejemplo.invalid';
  prefs.resetRecoveryFile(fixture.state.session);
  assert.equal(prefs.getRecoveryState().recoveryFileName, null);
  await prefs.loadRecoveryFile(fixture.state.session);
  assert.equal(prefs.getRecoveryState().recoveryFileName, 'bea.epk');

  fixture.state.session = 'carla@ejemplo.invalid';
  prefs.resetRecoveryFile(fixture.state.session);
  await prefs.loadRecoveryFile(fixture.state.session);
  assert.equal(prefs.getRecoveryState().recoveryFileName, null);
  assert.equal(prefs.getRecoveryState().optIn, false);
});

test('missing or wrong recovery file keeps manual unlock, allows reselect and forget', async () => {
  const fixture = createFixture({
    files: { 'ana@ejemplo.invalid': 'rota.epk' },
    unlockFileResult: 'error',
    chooseResult: 'nueva.epk',
  });
  fixture.state.session = 'ana@ejemplo.invalid';
  const prefs = new AuthPreferences({ bridge: fixture.bridge });
  await prefs.loadRecoveryFile(fixture.state.session);
  assert.equal(prefs.getRecoveryState().recoveryFileName, 'rota.epk');

  const failed = await prefs.unlockWithRecoveryFile();
  assert.equal(failed.ok, false);
  const afterFailure = prefs.getRecoveryState();
  assert.equal(afterFailure.recoveryFileName, 'rota.epk');
  assert.equal(afterFailure.optIn, true);
  assert.equal(afterFailure.feedbackIsError, true);
  assert.match(afterFailure.feedback, /No se pudo desbloquear con el archivo/);
  assert.equal(fixture.state.unlocked, false);

  // Manual paste path keeps working independently after the file failure.
  await fixture.bridge.call('unlock', { recoveryKey: 'clave-manual-correcta' });
  assert.equal(fixture.state.unlocked, true);
  fixture.state.unlocked = false;

  fixture.config.chooseResult = 'nueva.epk';
  fixture.config.unlockFileResult = 'ok';
  const reselected = await prefs.chooseRecoveryFile();
  assert.equal(reselected.ok, true);
  assert.equal(prefs.getRecoveryState().recoveryFileName, 'nueva.epk');
  assert.equal((await prefs.unlockWithRecoveryFile()).ok, true);

  fixture.config.unlockFileResult = 'error';
  const forgotten = await prefs.forgetRecoveryFile();
  assert.equal(forgotten.ok, true);
  const afterForget = prefs.getRecoveryState();
  assert.equal(afterForget.recoveryFileName, null);
  assert.equal(afterForget.optIn, false);
  assert.equal(afterForget.feedback, 'Archivo olvidado.');
  assert.equal(fixture.state.files.has('ana@ejemplo.invalid'), false);

  fixture.config.forgetError = 'No se pudo borrar la preferencia.';
  fixture.state.files.set('ana@ejemplo.invalid', 'nueva.epk');
  prefs.resetRecoveryFile('ana@ejemplo.invalid');
  fixture.calls.length = 0;
  await prefs.loadRecoveryFile('ana@ejemplo.invalid');
  const failedForget = await prefs.forgetRecoveryFile();
  assert.equal(failedForget.ok, false);
  assert.equal(prefs.getRecoveryState().recoveryFileName, 'nueva.epk');
  assert.equal(prefs.getRecoveryState().feedbackIsError, true);
});

test('account with no remembered keys uses manual unlock and never calls file unlock blindly', async () => {
  const fixture = createFixture({ files: {} });
  fixture.state.session = 'sin-claves@ejemplo.invalid';
  const prefs = new AuthPreferences({ bridge: fixture.bridge });
  await prefs.loadRecoveryFile(fixture.state.session);
  assert.equal(prefs.getRecoveryState().recoveryFileName, null);
  assert.equal(prefs.getRecoveryState().optIn, false);

  const noFile = await prefs.unlockWithRecoveryFile();
  assert.deepEqual(noFile, { ok: false, reason: 'no_file' });
  assert.equal(
    fixture.calls.some((call) => call.action === 'unlock_recovery_file'),
    false,
  );
  assert.equal(fixture.state.unlocked, false);

  await fixture.bridge.call('unlock', { recoveryKey: 'clave-manual-correcta' });
  assert.equal(fixture.state.unlocked, true);
});

test('recovery_file lookup failure is non-fatal and leaves manual unlock available', async () => {
  const fixture = createFixture({ loadFileError: 'No se pudo leer la preferencia local.' });
  fixture.state.session = 'ana@ejemplo.invalid';
  const prefs = new AuthPreferences({ bridge: fixture.bridge });
  await prefs.loadRecoveryFile(fixture.state.session);
  const state = prefs.getRecoveryState();
  assert.equal(state.recoveryFileName, null);
  assert.equal(state.feedbackIsError, true);
  assert.match(state.feedback, /No se pudo consultar el archivo recordado/);
  await fixture.bridge.call('unlock', { recoveryKey: 'clave-manual-correcta' });
  assert.equal(fixture.state.unlocked, true);
});
