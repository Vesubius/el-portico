import { createBridge, safeErrorMessage } from './bridge.js';
import { DraftController, createFragmentId } from './draft.js';
import {
  hasVisibleContent,
  normalizeBooks,
  normalizePauseSeconds,
  parsePauseInput,
  resolvePauseCommit,
  validateBookName,
} from './model.js';

import { AuthPreferences, buildCredentialsPayload } from './prefs.js';

const bridge = createBridge();
const prefs = new AuthPreferences({ bridge, onState: ({ recovery }) => renderRecoveryFile(recovery) });
const $ = (selector) => document.querySelector(selector);

const screens = {
  boot: $('#boot-screen'),
  fatal: $('#fatal-screen'),
  auth: $('#auth-screen'),
  createKey: $('#create-key-screen'),
  recoveryKit: $('#recovery-kit-screen'),
  unlock: $('#unlock-screen'),
  app: $('#app-screen'),
};

const fatalMessage = $('#fatal-message');

const authTabSignin = $('#auth-tab-signin');
const authTabSignup = $('#auth-tab-signup');
const signinForm = $('#signin-form');
const signinEmail = $('#signin-email');
const signinPassword = $('#signin-password');
const signinRemember = $('#signin-remember-email');
const signupRemember = $('#signup-remember-email');
const signinError = $('#signin-error');
const signinSubmit = $('#signin-submit');
const signupForm = $('#signup-form');
const signupEmail = $('#signup-email');
const signupPassword = $('#signup-password');
const signupError = $('#signup-error');
const signupSubmit = $('#signup-submit');

const createKeyButton = $('#create-key-button');
const createKeySignout = $('#create-key-signout');
const createKeyError = $('#create-key-error');

const recoveryKeyOutput = $('#recovery-key-output');
const copyRecoveryKey = $('#copy-recovery-key');
const downloadRecoveryKey = $('#download-recovery-key');
const recoveryKitFeedback = $('#recovery-kit-feedback');
const recoveryKitConfirm = $('#recovery-kit-confirm');
const recoveryKitError = $('#recovery-kit-error');
const recoveryKitContinue = $('#recovery-kit-continue');

const unlockForm = $('#unlock-form');
const unlockKey = $('#unlock-key');
const unlockError = $('#unlock-error');
const unlockSubmit = $('#unlock-submit');
const unlockSignout = $('#unlock-signout');
const unlockCreateKeyLink = $('#unlock-create-key-link');
const unlockCreateKeyPanel = $('#unlock-create-key-panel');
const unlockCreateKey = $('#unlock-create-key');
const filePanels = ['unlock', 'reader'].map((view) => ({
  optIn: $(`#${view}-remember-file`), choose: $(`#${view}-choose-file`),
  forget: $(`#${view}-forget-file`), current: $(`#${view}-file-current`),
  feedback: $(`#${view}-file-feedback`),
}));
const fileConfirm = $('#unlock-unlock-file');

const accountMeta = $('#account-meta');
const tabRead = $('#tab-read');
const tabWrite = $('#tab-write');
const signOutButton = $('#sign-out-button');
const triptych = $('#triptych');
const reader = $('#reader');
const readerHeading = $('#reader-heading');
const bookLabel = $('#book-label');
const originLabel = $('#origin-label');
const renameBookButton = $('#rename-book');
const readerEmpty = $('#reader-empty');
const readerEmptyCopy = $('#reader-empty-copy');
const navePages = $('#nave-pages');
const nave = $('#nave');
const outsideCopy = $('#outside-copy');
const insideCopy = $('#inside-copy');
const leafCount = $('#leaf-count');
const outsideDate = $('#outside-date');
const folioLabel = $('#folio-label');
const pageStatus = $('#page-status');
const prevPage = $('#prev-page');
const nextPage = $('#next-page');
const writeHere = $('#write-here');
const stashSecondsInput = $('#stash-seconds');
const stashSecondsError = $('#stash-seconds-error');

const writer = $('#writer');
const writerBook = $('#writer-book');
const entryForm = $('#entry-form');
const pendingDraft = $('#pending-draft');
const pendingLabel = $('#pending-label');
const pendingStatus = $('#pending-status');
const pendingOutsideField = $('#pending-outside-field');
const pendingInsideField = $('#pending-inside-field');
const pendingOutside = $('#pending-outside');
const pendingInside = $('#pending-inside');
const outsideInput = $('#outside-input');
const insideInput = $('#inside-input');
const writerFeedback = $('#writer-feedback');
const sealNow = $('#seal-now');
const leaveWriter = $('#leave-writer');
const retryStash = $('#retry-stash');
const globalStatus = $('#global-status');

const renameModal = $('#rename-modal');
const renameForm = $('#rename-form');
const renameInput = $('#rename-input');
const renameError = $('#rename-error');
const renameSave = $('#rename-save');
const renameCancel = $('#rename-cancel');

const booksById = new Map();
let appState = {
  signedIn: false,
  unlocked: false,
  email: '',
  books: normalizeBooks([]),
  pauseSeconds: normalizePauseSeconds(30),
};
let authMode = 'signin';
let authBusy = false;
let signOutBusy = false;
let createKeyBusy = false;
let unlockBusy = false;
let recoveryKitBusy = false;
let recoveryKeyValue = '';

let currentView = 'reader';
let currentBookId = 'sombra';
let entries = [];
let pageIndex = 0;
let entriesSeq = 0;
let loadingEntries = false;
let readerError = '';

const controllers = new Map();
let writerBusy = false;
let writerOpening = false;
let activeSealRetry = null;
let pauseSaving = false;
let renameBusy = false;
let renameBookId = null;

function showScreen(name) {
  for (const [key, element] of Object.entries(screens)) {
    element.hidden = key !== name;
  }
}

function announce(message) {
  globalStatus.textContent = '';
  window.setTimeout(() => {
    globalStatus.textContent = message;
  }, 20);
}

function normalizeState(raw) {
  const source = raw && typeof raw === 'object' ? raw : {};
  return {
    signedIn: Boolean(source.signedIn),
    unlocked: Boolean(source.unlocked),
    email: typeof source.email === 'string' ? source.email : '',
    books: normalizeBooks(source.books),
    pauseSeconds: normalizePauseSeconds(source.pauseSeconds),
  };
}

function rebuildBooksMap() {
  booksById.clear();
  for (const book of appState.books) booksById.set(book.id, book);
}

function getBook(bookId) {
  return booksById.get(bookId) || appState.books[0] || { id: bookId, name: bookId };
}

function formatDate(iso) {
  if (typeof iso !== 'string' || !iso.trim()) return 'fecha guardada';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return 'fecha guardada';
  try {
    return new Intl.DateTimeFormat('es', { dateStyle: 'medium', timeStyle: 'short' }).format(date);
  } catch {
    return 'fecha guardada';
  }
}

function triggerSync() {
  try {
    const pending = bridge.call('sync', {});
    if (pending && typeof pending.catch === 'function') pending.catch(() => {});
  } catch {
    // Sync is opportunistic; Rust also syncs on its own schedule.
  }
}

/* ---------- Account and key screens ---------- */

function setAuthMode(mode) {
  authMode = mode === 'signup' ? 'signup' : 'signin';
  signinForm.hidden = authMode !== 'signin';
  signupForm.hidden = authMode !== 'signup';
  authTabSignin.setAttribute('aria-pressed', authMode === 'signin' ? 'true' : 'false');
  authTabSignup.setAttribute('aria-pressed', authMode === 'signup' ? 'true' : 'false');
  signinError.textContent = '';
  signupError.textContent = '';
}

function setAuthBusy(busy) {
  authBusy = Boolean(busy);
  signinSubmit.disabled = authBusy;
  signupSubmit.disabled = authBusy;
  authTabSignin.disabled = authBusy;
  authTabSignup.disabled = authBusy;
}

function showAuthScreen() {
  setAuthMode('signin');
  setAuthBusy(false);
  showScreen('auth');
  signinEmail.focus();
  prefs.loadRememberedEmail().then((email) => {
    if (email && !screens.auth.hidden && !signinEmail.value && !authBusy) {
      signinEmail.value = email;
      signinRemember.checked = true;
    }
  });
}

function clearRecoveryKeyMemory() {
  recoveryKeyValue = '';
  recoveryKeyOutput.textContent = '';
  recoveryKitFeedback.textContent = '';
  recoveryKitError.textContent = '';
  recoveryKitConfirm.checked = false;
  recoveryKitContinue.disabled = true;
}

function showCreateKeyScreen() {
  createKeyError.textContent = '';
  createKeyBusy = false;
  createKeyButton.disabled = false;
  createKeySignout.disabled = false;
  showScreen('createKey');
  createKeyButton.focus();
}

function showRecoveryKit(key) {
  recoveryKeyValue = key;
  recoveryKeyOutput.textContent = key;
  recoveryKitFeedback.textContent = '';
  recoveryKitError.textContent = '';
  recoveryKitConfirm.checked = false;
  recoveryKitContinue.disabled = true;
  recoveryKitBusy = false;
  showScreen('recoveryKit');
  recoveryKeyOutput.focus();
}

function renderRecoveryFile(state = prefs.getRecoveryState()) {
  const busy = unlockBusy || signOutBusy || state.busy;
  const hasFile = Boolean(state.recoveryFileName);
  for (const { optIn, choose, forget, current, feedback } of filePanels) {
    current.textContent = state.recoveryFileLoading ? 'Consultando la ubicación…' : hasFile
      ? `Archivo recordado: ${state.recoveryFileName}` : 'Sin archivo recordado en este dispositivo.';
    optIn.checked = state.optIn;
    optIn.disabled = busy || hasFile || state.recoveryFileLoading;
    choose.textContent = hasFile ? 'Elegir otro archivo…' : 'Elegir archivo…';
    choose.disabled = busy || !state.optIn || state.recoveryFileLoading;
    forget.hidden = !hasFile;
    forget.disabled = busy;
    feedback.textContent = state.feedback;
    feedback.classList.toggle('is-error', state.feedbackIsError);
  }
  fileConfirm.hidden = !hasFile;
  fileConfirm.disabled = busy || !hasFile;
  unlockSubmit.disabled = unlockSignout.disabled = unlockCreateKey.disabled = busy;
}

async function confirmRecoveryFile() {
  if (unlockBusy || signOutBusy || prefs.getRecoveryState().busy) return;
  unlockBusy = true;
  try {
    if ((await prefs.unlockWithRecoveryFile()).ok) {
      unlockKey.value = '';
      await refreshState({ resetReader: true, triggerSync: true });
    }
  } catch (error) {
    unlockError.textContent = safeErrorMessage(error);
  } finally {
    unlockBusy = false;
    renderRecoveryFile();
  }
}

function showUnlockScreen() {
  unlockError.textContent = '';
  unlockKey.value = '';
  unlockCreateKeyPanel.hidden = true;
  unlockBusy = false;
  unlockSubmit.disabled = false;
  unlockSignout.disabled = false;
  showScreen('unlock');
  unlockKey.focus();
  prefs.loadRecoveryFile(appState.email);
}

async function refreshState(options = {}) {
  const raw = await bridge.call('state', {});
  handleState(raw, options);
  return raw;
}

function handleState(raw, options = {}) {
  appState = normalizeState(raw);
  rebuildBooksMap();
  for (const controller of controllers.values()) {
    controller.setPauseSeconds(appState.pauseSeconds);
  }

  if (!appState.signedIn) {
    showAuthScreen();
    return;
  }
  if (!appState.unlocked) {
    if (options.justSignedUp) showCreateKeyScreen();
    else showUnlockScreen();
    return;
  }

  if (!booksById.has(currentBookId)) {
    currentBookId = appState.books[0] ? appState.books[0].id : 'sombra';
  }

  showScreen('app');
  const fileState = prefs.getRecoveryState();
  if (fileState.accountKey !== appState.email || (!fileState.recoveryFileLoaded && !fileState.recoveryFileLoading)) {
    prefs.loadRecoveryFile(appState.email);
  }
  accountMeta.textContent = appState.email ? `Cuenta: ${appState.email}` : 'Cuenta activa';
  if (!pauseSaving) {
    stashSecondsInput.value = String(appState.pauseSeconds);
    stashSecondsInput.removeAttribute('aria-invalid');
    stashSecondsError.textContent = '';
  }

  if (options.resetReader) {
    currentView = 'reader';
    applyViewDom('reader');
    entries = [];
    pageIndex = 0;
    loadingEntries = false;
    readerError = '';
    entriesSeq += 1;
  }

  renderBays();
  renderReader();
  updateWriterBookLabel();

  if (options.resetReader) {
    loadEntries(currentBookId);
  }
  if (options.resetReader || options.triggerSync) {
    triggerSync();
  }
}

function resetSessionState() {
  prefs.resetAll();
  signinRemember.checked = signupRemember.checked = false;
  for (const controller of controllers.values()) controller.dispose();
  controllers.clear();
  entries = [];
  pageIndex = 0;
  entriesSeq += 1;
  loadingEntries = false;
  readerError = '';
  currentBookId = 'sombra';
  currentView = 'reader';
  applyViewDom('reader');
  writerBusy = false;
  writerOpening = false;
  activeSealRetry = null;
  pauseSaving = false;
  stashSecondsInput.disabled = false;
  renameBookId = null;
  renameModal.hidden = true;
  signinPassword.value = '';
  signupPassword.value = '';
  signinEmail.value = '';
  signupEmail.value = '';
  unlockKey.value = '';
  outsideInput.value = '';
  insideInput.value = '';
  retryStash.hidden = true;
  setWriterFeedback('');
  clearRecoveryKeyMemory();
}

function validateEmail(raw) {
  const email = String(raw ?? '').trim();
  if (!email) return { ok: false, email: '', error: 'Ingresá tu correo electrónico.' };
  if (!/^[^\s@]+@[^\s@]+$/.test(email)) {
    return { ok: false, email, error: 'Ingresá un correo electrónico válido.' };
  }
  return { ok: true, email, error: '' };
}

async function handleSignInSubmit(event) {
  event.preventDefault();
  if (authBusy) return;
  const validation = validateEmail(signinEmail.value);
  if (!validation.ok) {
    signinError.textContent = validation.error;
    signinEmail.focus();
    return;
  }
  const password = signinPassword.value;
  if (!password) {
    signinError.textContent = 'Ingresá tu contraseña.';
    signinPassword.focus();
    return;
  }
  signinError.textContent = '';
  setAuthBusy(true);
  try {
    const result = await bridge.call('sign_in', buildCredentialsPayload(validation.email, password, signinRemember.checked));
    signinPassword.value = '';
    await refreshState({ resetReader: true });
    if (result?.preferenceWarning) unlockError.textContent = result.preferenceWarning;
  } catch (error) {
    signinError.textContent = safeErrorMessage(error);
  } finally {
    setAuthBusy(false);
  }
}

async function handleSignUpSubmit(event) {
  event.preventDefault();
  if (authBusy) return;
  const validation = validateEmail(signupEmail.value);
  if (!validation.ok) {
    signupError.textContent = validation.error;
    signupEmail.focus();
    return;
  }
  const password = signupPassword.value;
  if (password.length < 8) {
    signupError.textContent = 'La contraseña debe tener al menos 8 caracteres.';
    signupPassword.focus();
    return;
  }
  signupError.textContent = '';
  setAuthBusy(true);
  try {
    const result = await bridge.call('sign_up', buildCredentialsPayload(validation.email, password, signupRemember.checked));
    signupPassword.value = '';
    await refreshState({ justSignedUp: true, resetReader: true });
    if (result?.preferenceWarning) createKeyError.textContent = result.preferenceWarning;
  } catch (error) {
    signupError.textContent = safeErrorMessage(error);
  } finally {
    setAuthBusy(false);
  }
}

async function runCreateKey() {
  if (createKeyBusy) return;
  createKeyBusy = true;
  createKeyButton.disabled = true;
  createKeySignout.disabled = true;
  createKeyError.textContent = '';
  try {
    const result = await bridge.call('create_key', {});
    const key = result && typeof result.recoveryKey === 'string' ? result.recoveryKey.trim() : '';
    if (!key) {
      throw new Error('La aplicación nativa no devolvió un código de recuperación.');
    }
    showRecoveryKit(key);
  } catch (error) {
    createKeyError.textContent = safeErrorMessage(error);
  } finally {
    createKeyBusy = false;
    if (!screens.createKey.hidden) {
      createKeyButton.disabled = false;
      createKeySignout.disabled = false;
    }
  }
}

async function runCreateKeyFromUnlock() {
  if (unlockBusy || signOutBusy || prefs.getRecoveryState().busy) return;
  unlockBusy = true;
  renderRecoveryFile();
  unlockError.textContent = '';
  try {
    const result = await bridge.call('create_key', {});
    const key = result && typeof result.recoveryKey === 'string' ? result.recoveryKey.trim() : '';
    if (!key) {
      throw new Error('La aplicación nativa no devolvió un código de recuperación.');
    }
    showRecoveryKit(key);
  } catch (error) {
    unlockError.textContent = safeErrorMessage(error);
  } finally {
    unlockBusy = false;
    renderRecoveryFile();
  }
}

async function handleRecoveryKitContinue() {
  if (recoveryKitBusy || !recoveryKitConfirm.checked || !recoveryKeyValue) return;
  recoveryKitBusy = true;
  recoveryKitContinue.disabled = true;
  recoveryKitError.textContent = '';
  try {
    let raw = await bridge.call('state', {});
    let next = normalizeState(raw);
    if (next.signedIn && !next.unlocked) {
      await bridge.call('unlock', { recoveryKey: recoveryKeyValue });
      raw = await bridge.call('state', {});
      next = normalizeState(raw);
    }
    clearRecoveryKeyMemory();
    handleState(raw, { resetReader: true, triggerSync: true });
  } catch (error) {
    recoveryKitError.textContent = safeErrorMessage(error);
  } finally {
    recoveryKitBusy = false;
    if (!screens.recoveryKit.hidden) {
      recoveryKitContinue.disabled = !recoveryKitConfirm.checked;
    }
  }
}

async function handleCopyRecoveryKey() {
  if (!recoveryKeyValue) return;
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
      await navigator.clipboard.writeText(recoveryKeyValue);
      recoveryKitFeedback.textContent = 'Código copiado.';
      return;
    }
  } catch {
    // Fall through to the manual instruction.
  }
  recoveryKitFeedback.textContent = 'No se pudo copiar automáticamente. Seleccioná el código y copialo.';
}

function handleDownloadRecoveryKey() {
  if (!recoveryKeyValue) return;
  const content = [
    'El pórtico — clave de recuperación',
    '',
    recoveryKeyValue,
    '',
    'Guardala en un lugar seguro. Sin este código no se pueden recuperar tus hojas cifradas.',
    '',
  ].join('\n');
  const blob = new Blob([content], { type: 'text/plain;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = 'el-portico-clave-recuperacion.txt';
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  recoveryKitFeedback.textContent = 'Archivo de recuperación descargado.';
}

async function handleUnlockSubmit(event) {
  event.preventDefault();
  if (unlockBusy || signOutBusy || prefs.getRecoveryState().busy) return;
  const key = unlockKey.value.trim();
  if (!key) {
    unlockError.textContent = 'Ingresá tu código de recuperación.';
    unlockKey.focus();
    return;
  }
  unlockError.textContent = '';
  unlockBusy = true;
  renderRecoveryFile();
  try {
    await bridge.call('unlock', { recoveryKey: key });
    unlockKey.value = '';
    await refreshState({ resetReader: true, triggerSync: true });
  } catch (error) {
    unlockError.textContent = safeErrorMessage(error);
  } finally {
    unlockBusy = false;
    renderRecoveryFile();
  }
}

async function signOutFlow(targetError) {
  if (signOutBusy) return;
  signOutBusy = true;
  renderRecoveryFile();
  if (targetError) targetError.textContent = '';
  try {
    await bridge.call('sign_out', {});
    resetSessionState();
    try {
      await refreshState();
    } catch {
      showAuthScreen();
    }
  } catch (error) {
    const message = safeErrorMessage(error);
    if (targetError) targetError.textContent = message;
    else announce(message);
  } finally {
    signOutBusy = false;
    renderRecoveryFile();
  }
}

async function handleAppSignOut() {
  if (signOutBusy || writerBusy) return;
  if (currentView === 'writer') {
    const controller = controllers.get(currentBookId);
    if (controller) {
      setWriterBusy(true);
      try {
        const ok = await controller.flushStash();
        if (!ok) {
          throw new Error('No se pudo guardar el borrador antes de cerrar sesión.');
        }
      } catch (error) {
        const message = safeErrorMessage(error);
        setWriterFeedback(message, true);
        announce(message);
        setWriterBusy(false);
        return;
      }
      setWriterBusy(false);
    }
  }
  signOutButton.disabled = true;
  try {
    await signOutFlow(globalStatus);
  } finally {
    signOutButton.disabled = false;
  }
}

/* ---------- Reader ---------- */

function applyViewDom(view) {
  currentView = view;
  reader.hidden = view !== 'reader';
  writer.hidden = view !== 'writer';
  tabRead.setAttribute('aria-pressed', view === 'reader' ? 'true' : 'false');
  tabWrite.setAttribute('aria-pressed', view === 'writer' ? 'true' : 'false');
}

function renderBays() {
  const bays = triptych.querySelectorAll('.bay');
  for (const bay of bays) {
    const bookId = bay.dataset.book;
    const book = getBook(bookId);
    const nameElement = bay.querySelector('[data-book-name]');
    if (nameElement) nameElement.textContent = book.name;
    const active = bookId === currentBookId;
    bay.setAttribute('aria-pressed', active ? 'true' : 'false');
    const stateElement = bay.querySelector('.bay-state');
    if (stateElement) stateElement.textContent = active ? 'Abierto' : 'Abrir';
  }
}

function updateWriterBookLabel() {
  const book = getBook(currentBookId);
  writerBook.textContent = book.name;
}

function renderEntryText(element, text) {
  const raw = typeof text === 'string' ? text : '';
  const hasText = raw.trim() !== '';
  element.textContent = hasText ? raw : 'Sin anotar.';
  element.classList.toggle('is-empty', !hasText);
}

function renderReader(animate = false) {
  const book = getBook(currentBookId);
  const name = book.name;

  bookLabel.textContent = name;
  updateWriterBookLabel();
  writeHere.textContent = `Escribir en ${name}`;
  writeHere.setAttribute('aria-label', `Escribir una hoja nueva en ${name}`);
  renderBays();

  if (loadingEntries) {
    navePages.hidden = true;
    readerEmpty.hidden = false;
    originLabel.textContent = 'Cargando…';
    readerEmptyCopy.textContent = `Cargando las hojas de ${name}…`;
    pageStatus.textContent = 'Cargando…';
    prevPage.disabled = true;
    nextPage.disabled = true;
    outsideCopy.textContent = '';
    insideCopy.textContent = '';
    leafCount.textContent = '';
    outsideDate.textContent = '';
    folioLabel.textContent = '';
    return;
  }

  if (readerError) {
    navePages.hidden = true;
    readerEmpty.hidden = false;
    originLabel.textContent = 'Error';
    readerEmptyCopy.textContent = `No se pudieron cargar las hojas: ${readerError}`;
    pageStatus.textContent = 'No se pudieron cargar las hojas';
    prevPage.disabled = true;
    nextPage.disabled = true;
    outsideCopy.textContent = '';
    insideCopy.textContent = '';
    leafCount.textContent = '';
    outsideDate.textContent = '';
    folioLabel.textContent = '';
    return;
  }

  if (!entries.length) {
    navePages.hidden = true;
    readerEmpty.hidden = false;
    originLabel.textContent = 'Sin hojas selladas';
    readerEmptyCopy.textContent = `Todavía no hay hojas selladas en ${name}. Cuando selles una hoja, queda acá para leerla.`;
    pageStatus.textContent = 'Sin hojas selladas';
    prevPage.disabled = true;
    nextPage.disabled = true;
    outsideCopy.textContent = '';
    insideCopy.textContent = '';
    leafCount.textContent = '';
    outsideDate.textContent = '';
    folioLabel.textContent = '';
    nave.classList.remove('is-turning');
    return;
  }

  navePages.hidden = false;
  readerEmpty.hidden = true;
  if (pageIndex < 0) pageIndex = 0;
  if (pageIndex >= entries.length) pageIndex = entries.length - 1;
  const entry = entries[pageIndex];
  const dateText = formatDate(entry.createdAt);

  renderEntryText(outsideCopy, entry.outside);
  renderEntryText(insideCopy, entry.inside);
  originLabel.textContent = `Hoja sellada · ${dateText}`;
  leafCount.textContent = `Hoja ${pageIndex + 1} / ${entries.length}`;
  outsideDate.textContent = dateText;
  folioLabel.textContent = `Hoja ${String(pageIndex + 1).padStart(2, '0')}`;
  pageStatus.textContent = `Hoja ${pageIndex + 1} de ${entries.length} · ${dateText}`;
  prevPage.disabled = pageIndex === 0;
  nextPage.disabled = pageIndex === entries.length - 1;

  if (animate) {
    nave.classList.remove('is-turning');
    void nave.offsetWidth;
    nave.classList.add('is-turning');
  }
}

async function loadEntries(bookId, { selectLast = false } = {}) {
  const seq = ++entriesSeq;
  loadingEntries = true;
  readerError = '';
  if (bookId === currentBookId) renderReader();
  try {
    const result = await bridge.call('list_entries', { bookId });
    if (seq !== entriesSeq || bookId !== currentBookId) return;
    const rawEntries = Array.isArray(result && result.entries) ? result.entries : [];
    entries = rawEntries
      .filter((entry) => entry && typeof entry === 'object')
      .map((entry) => ({
        id: typeof entry.id === 'string' ? entry.id : String(entry.id ?? ''),
        createdAt: typeof entry.createdAt === 'string' ? entry.createdAt : '',
        outside: typeof entry.outside === 'string' ? entry.outside : '',
        inside: typeof entry.inside === 'string' ? entry.inside : '',
      }));
    loadingEntries = false;
    if (selectLast) pageIndex = Math.max(0, entries.length - 1);
    else pageIndex = Math.min(pageIndex, Math.max(0, entries.length - 1));
    renderReader();
  } catch (error) {
    if (seq !== entriesSeq || bookId !== currentBookId) return;
    loadingEntries = false;
    entries = [];
    pageIndex = 0;
    readerError = safeErrorMessage(error);
    renderReader();
    announce(`No se pudieron cargar las hojas: ${readerError}`);
  }
}

async function selectBook(bookId) {
  if (currentView !== 'reader') return;
  if (!booksById.has(bookId)) return;
  if (bookId === currentBookId && !readerError && !loadingEntries) {
    renderReader();
    return;
  }
  currentBookId = bookId;
  pageIndex = 0;
  entries = [];
  readerError = '';
  loadingEntries = true;
  renderBays();
  updateWriterBookLabel();
  renderReader();
  await loadEntries(bookId);
}

function turnPage(delta) {
  if (loadingEntries || readerError || !entries.length) return;
  const next = pageIndex + delta;
  if (next < 0 || next >= entries.length) return;
  pageIndex = next;
  renderReader(true);
}

/* ---------- Preferences ---------- */

function handlePauseInput() {
  const parsed = parsePauseInput(stashSecondsInput.value);
  if (parsed.ok) {
    stashSecondsError.textContent = '';
    stashSecondsInput.removeAttribute('aria-invalid');
  } else {
    stashSecondsError.textContent = parsed.error;
    stashSecondsInput.setAttribute('aria-invalid', 'true');
  }
}

async function commitPauseSeconds() {
  if (pauseSaving) return;
  const resolved = resolvePauseCommit(stashSecondsInput.value, appState.pauseSeconds);
  stashSecondsInput.value = String(resolved.value);
  stashSecondsInput.removeAttribute('aria-invalid');
  stashSecondsError.textContent = resolved.message;
  if (resolved.value === appState.pauseSeconds) return;

  pauseSaving = true;
  stashSecondsInput.disabled = true;
  try {
    await bridge.call('set_pause', { seconds: resolved.value });
    const raw = await bridge.call('state', {});
    handleState(raw);
    if (resolved.message) stashSecondsError.textContent = resolved.message;
    else stashSecondsError.textContent = '';
  } catch (error) {
    stashSecondsInput.value = String(appState.pauseSeconds);
    stashSecondsError.textContent = safeErrorMessage(error);
  } finally {
    pauseSaving = false;
    stashSecondsInput.disabled = false;
  }
}

/* ---------- Writer and draft ---------- */

function setWriterFeedback(message, isError = false) {
  writerFeedback.textContent = message || '';
  writerFeedback.classList.toggle('is-error', Boolean(isError));
}

function setTextareaValue(textarea, value) {
  if (textarea.value === value) return;
  textarea.value = value;
  if (document.activeElement === textarea) {
    const end = textarea.value.length;
    try {
      textarea.setSelectionRange(end, end);
    } catch {
      // Ignore selection APIs unavailable in some webviews.
    }
  }
}

function renderPendingState(pending) {
  if (!pending) {
    pendingDraft.hidden = true;
    pendingDraft.classList.remove('is-error');
    pendingLabel.textContent = '';
    pendingStatus.textContent = '';
    pendingOutside.textContent = '';
    pendingInside.textContent = '';
    pendingOutsideField.hidden = false;
    pendingInsideField.hidden = false;
    return;
  }
  const failed = Boolean(pending.failed);
  pendingDraft.hidden = false;
  pendingDraft.classList.toggle('is-error', failed);
  pendingLabel.textContent = failed ? 'No se pudo guardar este texto' : 'Guardando detrás de la hoja…';
  pendingStatus.textContent = failed ? 'Sin guardar' : 'En espera';
  const hasOutside = typeof pending.outside === 'string' && pending.outside.trim() !== '';
  const hasInside = typeof pending.inside === 'string' && pending.inside.trim() !== '';
  pendingOutsideField.hidden = !hasOutside;
  pendingInsideField.hidden = !hasInside;
  pendingOutside.textContent = hasOutside ? pending.outside : '';
  pendingInside.textContent = hasInside ? pending.inside : '';
}

function syncWriterFromState(state) {
  setTextareaValue(outsideInput, state.visible.outside);
  setTextareaValue(insideInput, state.visible.inside);
  renderPendingState(state.pending || null);
}

function getController(bookId) {
  if (controllers.has(bookId)) return controllers.get(bookId);
  const controller = new DraftController({
    bookId,
    pauseSeconds: appState.pauseSeconds,
    stash: async (payload) => {
      await bridge.call('stash', payload);
    },
    onUpdate: (state) => {
      if (bookId === currentBookId && currentView === 'writer') {
        syncWriterFromState(state);
        updateWriterControls();
      }
    },
    onStashSaved: () => {
      if (bookId === currentBookId && currentView === 'writer') {
        retryStash.hidden = true;
        setWriterFeedback('Lo que estaba en espera se guardó detrás de la hoja.');
        updateWriterControls();
      }
    },
    onError: (error) => {
      if (bookId === currentBookId && currentView === 'writer') {
        const message = `No se pudo guardar el texto en espera: ${safeErrorMessage(error)}`;
        retryStash.hidden = false;
        setWriterFeedback(message, true);
        announce(message);
        updateWriterControls();
      }
    },
  });
  controllers.set(bookId, controller);
  return controller;
}

function updateWriterControls() {
  const controller = controllers.get(currentBookId);
  const canSeal = !writerBusy && Boolean(controller) && controller.hasAnyContent();
  sealNow.disabled = !canSeal;
  leaveWriter.disabled = writerBusy;
  retryStash.disabled = writerBusy;
}

function setWriterBusy(busy) {
  writerBusy = Boolean(busy);
  outsideInput.disabled = writerBusy;
  insideInput.disabled = writerBusy;
  leaveWriter.disabled = writerBusy;
  retryStash.disabled = writerBusy;
  if (writerBusy) sealNow.disabled = true;
  else updateWriterControls();
}

async function enterWriter() {
  if (currentView === 'writer') {
    insideInput.focus();
    return;
  }
  if (writerOpening || writerBusy) return;
  const bookId = currentBookId;
  writerOpening = true;
  try {
    const controller = getController(bookId);
    const result = await bridge.call('has_draft', { bookId });
    if (currentBookId !== bookId) return;
    applyViewDom('writer');
    controller.setHasDraft(Boolean(result && result.hasDraft));
    syncWriterFromState(controller.getState());
    retryStash.hidden = true;
    setWriterBusy(false);
    updateWriterBookLabel();
    if (controller.hasDraft) {
      setWriterFeedback('Hay texto guardado detrás de la hoja.');
    } else {
      setWriterFeedback('');
    }
    updateWriterControls();
    insideInput.focus();
  } catch (error) {
    announce(`No se pudo abrir la hoja: ${safeErrorMessage(error)}`);
  } finally {
    writerOpening = false;
  }
}

async function leaveWriterToReader() {
  if (currentView !== 'writer' || writerBusy) return;
  const controller = controllers.get(currentBookId);
  setWriterBusy(true);
  try {
    if (controller) {
      const ok = await controller.flushStash();
      if (!ok) {
        throw new Error('No se pudo guardar el borrador; tu texto sigue en la hoja.');
      }
    }
    retryStash.hidden = true;
    setWriterFeedback('');
    applyViewDom('reader');
    if (controller) syncWriterFromState(controller.getState());
    renderReader();
    readerHeading.focus();
  } catch (error) {
    const message = safeErrorMessage(error);
    setWriterFeedback(message, true);
    announce(message);
  } finally {
    setWriterBusy(false);
  }
}

async function handleRetryStash() {
  if (currentView !== 'writer' || writerBusy) return;
  const controller = controllers.get(currentBookId);
  if (!controller) return;
  retryStash.disabled = true;
  try {
    const ok = await controller.retryStash();
    if (ok) retryStash.hidden = true;
  } finally {
    retryStash.disabled = writerBusy;
    updateWriterControls();
  }
}

async function handleSealSubmit(event) {
  event.preventDefault();
  if (currentView !== 'writer' || writerBusy) return;
  const bookId = currentBookId;
  const controller = controllers.get(bookId);
  if (!controller) return;

  setWriterBusy(true);
  setWriterFeedback('Sellando hoja…');

  const settled = await controller.settleForSeal();
  if (!settled) {
    setWriterFeedback('No se pudo guardar el borrador antes de sellar. Tu texto sigue en la hoja.', true);
    announce('No se pudo sellar la hoja.');
    setWriterBusy(false);
    return;
  }

  const state = controller.getState();
  if (!hasVisibleContent(state.visible) && !state.hasDraft) {
    setWriterFeedback('Escribí algo o esperá a que haya texto guardado detrás para sellar.', true);
    setWriterBusy(false);
    return;
  }

  const outside = state.visible.outside;
  const inside = state.visible.inside;
  let payload;
  if (
    activeSealRetry &&
    activeSealRetry.bookId === bookId &&
    activeSealRetry.outside === outside &&
    activeSealRetry.inside === inside
  ) {
    payload = { bookId, fragmentId: activeSealRetry.fragmentId, outside, inside };
  } else {
    payload = { bookId, fragmentId: createFragmentId(), outside, inside };
  }
  activeSealRetry = payload;

  try {
    await bridge.call('seal_now', payload);
  } catch (error) {
    const message = `No se pudo sellar la hoja: ${safeErrorMessage(error)}`;
    setWriterFeedback(message, true);
    announce(message);
    setWriterBusy(false);
    return;
  }

  activeSealRetry = null;
  controller.clearAfterSeal();
  setTextareaValue(outsideInput, '');
  setTextareaValue(insideInput, '');
  retryStash.hidden = true;
  setWriterFeedback('Hoja sellada.');
  applyViewDom('reader');
  await loadEntries(bookId, { selectLast: true });
  setWriterBusy(false);
  announce('Hoja sellada.');
}

/* ---------- Rename ---------- */

function openRenameModal() {
  if (currentView !== 'reader' || !booksById.has(currentBookId)) return;
  renameBookId = currentBookId;
  renameInput.value = getBook(currentBookId).name;
  renameError.textContent = '';
  renameBusy = false;
  renameSave.disabled = false;
  renameCancel.disabled = false;
  renameModal.hidden = false;
  renameInput.focus();
  renameInput.select();
}

function closeRenameModal({ restoreFocus = true } = {}) {
  renameModal.hidden = true;
  renameBookId = null;
  renameBusy = false;
  renameSave.disabled = false;
  renameCancel.disabled = false;
  if (restoreFocus && currentView === 'reader' && !screens.app.hidden) {
    renameBookButton.focus();
  }
}

async function handleRenameSubmit(event) {
  event.preventDefault();
  if (renameBusy) return;
  const validation = validateBookName(renameInput.value);
  if (!validation.ok) {
    renameError.textContent = validation.error;
    renameInput.focus();
    return;
  }
  const bookId = renameBookId;
  if (!bookId) {
    closeRenameModal();
    return;
  }
  renameBusy = true;
  renameSave.disabled = true;
  renameCancel.disabled = true;
  renameError.textContent = '';
  try {
    await bridge.call('rename_book', { bookId, name: validation.name });
    const raw = await bridge.call('state', {});
    closeRenameModal({ restoreFocus: false });
    handleState(raw);
    announce(`Libro renombrado a ${validation.name}.`);
    if (!screens.app.hidden && currentView === 'reader') renameBookButton.focus();
  } catch (error) {
    renameError.textContent = safeErrorMessage(error);
  } finally {
    renameBusy = false;
    if (!renameModal.hidden) {
      renameSave.disabled = false;
      renameCancel.disabled = false;
    }
  }
}

/* ---------- Event wiring ---------- */

function bindEvents() {
  authTabSignin.addEventListener('click', () => setAuthMode('signin'));
  authTabSignup.addEventListener('click', () => setAuthMode('signup'));
  signinForm.addEventListener('submit', handleSignInSubmit);
  signupForm.addEventListener('submit', handleSignUpSubmit);

  createKeyButton.addEventListener('click', runCreateKey);
  createKeySignout.addEventListener('click', () => signOutFlow(createKeyError));
  unlockSignout.addEventListener('click', () => signOutFlow(unlockError));
  unlockCreateKey.addEventListener('click', runCreateKeyFromUnlock);
  unlockCreateKeyLink.addEventListener('click', () => {
    unlockCreateKeyPanel.hidden = !unlockCreateKeyPanel.hidden;
  });

  copyRecoveryKey.addEventListener('click', handleCopyRecoveryKey);
  downloadRecoveryKey.addEventListener('click', handleDownloadRecoveryKey);
  recoveryKitConfirm.addEventListener('change', () => {
    recoveryKitContinue.disabled = !recoveryKitConfirm.checked || recoveryKitBusy;
  });
  recoveryKitContinue.addEventListener('click', handleRecoveryKitContinue);

  unlockForm.addEventListener('submit', handleUnlockSubmit);
  for (const { optIn, choose, forget } of filePanels) {
    optIn.addEventListener('change', () => prefs.setOptIn(optIn.checked));
    choose.addEventListener('click', () => prefs.chooseRecoveryFile());
    forget.addEventListener('click', () => prefs.forgetRecoveryFile());
  }
  fileConfirm.addEventListener('click', confirmRecoveryFile);

  signOutButton.addEventListener('click', handleAppSignOut);

  triptych.addEventListener('click', (event) => {
    const bay = event.target.closest('.bay');
    if (!bay) return;
    selectBook(bay.dataset.book);
  });

  prevPage.addEventListener('click', () => turnPage(-1));
  nextPage.addEventListener('click', () => turnPage(1));
  writeHere.addEventListener('click', () => {
    if (currentView === 'reader') enterWriter();
  });

  tabRead.addEventListener('click', () => {
    if (writerBusy || writerOpening) return;
    if (currentView === 'writer') leaveWriterToReader();
    else readerHeading.focus();
  });
  tabWrite.addEventListener('click', () => {
    if (writerBusy || writerOpening) return;
    if (currentView === 'reader') enterWriter();
    else insideInput.focus();
  });

  stashSecondsInput.addEventListener('input', handlePauseInput);
  stashSecondsInput.addEventListener('change', commitPauseSeconds);
  stashSecondsInput.addEventListener('blur', commitPauseSeconds);
  stashSecondsInput.addEventListener('keydown', (event) => {
    if (event.key === 'Enter') {
      event.preventDefault();
      commitPauseSeconds();
    }
  });

  outsideInput.addEventListener('input', () => {
    if (currentView !== 'writer' || writerBusy) return;
    const controller = controllers.get(currentBookId);
    if (controller) controller.setField('outside', outsideInput.value);
  });
  insideInput.addEventListener('input', () => {
    if (currentView !== 'writer' || writerBusy) return;
    const controller = controllers.get(currentBookId);
    if (controller) controller.setField('inside', insideInput.value);
  });

  entryForm.addEventListener('submit', handleSealSubmit);
  leaveWriter.addEventListener('click', leaveWriterToReader);
  retryStash.addEventListener('click', handleRetryStash);

  renameBookButton.addEventListener('click', openRenameModal);
  renameForm.addEventListener('submit', handleRenameSubmit);
  renameCancel.addEventListener('click', () => closeRenameModal());
  renameModal.addEventListener('click', (event) => {
    if (event.target === renameModal) closeRenameModal();
  });

  nave.addEventListener('animationend', () => nave.classList.remove('is-turning'));

  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && !renameModal.hidden) {
      event.preventDefault();
      closeRenameModal();
      return;
    }
    if (currentView !== 'reader' || screens.app.hidden || !renameModal.hidden) return;
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    const target = event.target;
    const tag = target && target.tagName ? target.tagName.toLowerCase() : '';
    if (tag === 'input' || tag === 'textarea' || tag === 'select') return;
    if (event.key === 'ArrowLeft' && !prevPage.disabled) {
      event.preventDefault();
      turnPage(-1);
    } else if (event.key === 'ArrowRight' && !nextPage.disabled) {
      event.preventDefault();
      turnPage(1);
    }
  });

  window.addEventListener('online', () => {
    if (appState.signedIn && appState.unlocked) triggerSync();
  });
}

async function boot() {
  showScreen('boot');
  try {
    await refreshState({ resetReader: true, triggerSync: true });
  } catch (error) {
    screens.boot.hidden = true;
    screens.fatal.hidden = false;
    fatalMessage.textContent = safeErrorMessage(error);
  }
}

bindEvents();
boot();
