'use strict';

const { readFileSync } = require('node:fs');
const path = require('node:path');
const {
  initializeTestEnvironment,
  assertFails,
  assertSucceeds,
} = require('@firebase/rules-unit-testing');
const {
  doc,
  getDoc,
  setDoc,
  updateDoc,
  deleteDoc,
} = require('firebase/firestore');

const rules = readFileSync(path.join(__dirname, '..', 'firestore.rules'), 'utf8');
const PROJECT_ID = 'demo-el-portico';

async function main() {
  const env = await initializeTestEnvironment({
    projectId: PROJECT_ID,
    firestore: {
      rules,
      host: '127.0.0.1',
      port: 8080,
    },
  });

  try {
    await env.clearFirestore();

    const alice = env.authenticatedContext('alice', { email: 'alice@example.com' });
    const bob = env.authenticatedContext('bob', { email: 'bob@example.com' });
    const anon = env.unauthenticatedContext();
    const dbAlice = alice.firestore();
    const dbBob = bob.firestore();
    const dbAnon = anon.firestore();

    // Profile claim: only the owner, only schema=1, no update/delete.
    await assertSucceeds(setDoc(doc(dbAlice, 'users/alice'), { schema: 1 }));
    await assertFails(updateDoc(doc(dbAlice, 'users/alice'), { schema: 2 }));
    await assertFails(deleteDoc(doc(dbAlice, 'users/alice')));
    await assertFails(setDoc(doc(dbBob, 'users/bob'), { schema: 2 }));
    await assertFails(setDoc(doc(dbBob, 'users/bob'), { schema: 1, extra: true }));
    await assertFails(setDoc(doc(dbAnon, 'users/anon'), { schema: 1 }));
    await assertFails(setDoc(doc(dbBob, 'users/alice'), { schema: 1 }));

    // Owner encrypted meta/drafts: create and update, never foreign owner,
    // never delete, only the payload field.
    await assertSucceeds(
      setDoc(doc(dbAlice, 'users/alice/sealed_meta/main'), { payload: 'ciphertext-meta' })
    );
    await assertSucceeds(
      updateDoc(doc(dbAlice, 'users/alice/sealed_meta/main'), { payload: 'ciphertext-meta-2' })
    );
    await assertFails(
      setDoc(doc(dbAlice, 'users/alice/sealed_meta/other'), { payload: 'x' })
    );
    await assertFails(
      setDoc(doc(dbAlice, 'users/alice/sealed_meta/main'), { payload: '' })
    );
    await assertFails(
      setDoc(doc(dbAlice, 'users/alice/sealed_meta/main'), { payload: 'x', extra: 'plaintext' })
    );
    await assertFails(deleteDoc(doc(dbAlice, 'users/alice/sealed_meta/main')));
    await assertFails(
      setDoc(doc(dbBob, 'users/alice/sealed_meta/main'), { payload: 'bob-write' })
    );

    await assertSucceeds(
      setDoc(doc(dbAlice, 'users/alice/encrypted_drafts/sombra'), { payload: 'draft-a' })
    );
    await assertSucceeds(
      updateDoc(doc(dbAlice, 'users/alice/encrypted_drafts/sombra'), { payload: 'draft-b' })
    );
    await assertFails(
      setDoc(doc(dbAlice, 'users/alice/encrypted_drafts/otro'), { payload: 'draft' })
    );
    await assertFails(deleteDoc(doc(dbAlice, 'users/alice/encrypted_drafts/sombra')));
    await assertFails(
      setDoc(doc(dbBob, 'users/alice/encrypted_drafts/sombra'), { payload: 'draft-c' })
    );

    // Immutable sealed entries: own create/read only, never update or delete.
    const entryPath = 'users/alice/encrypted_entries/sombra__abc123';
    await assertSucceeds(
      setDoc(doc(dbAlice, entryPath), { payload: 'ciphertext-entry' })
    );
    await assertFails(updateDoc(doc(dbAlice, entryPath), { payload: 'changed' }));
    await assertFails(deleteDoc(doc(dbAlice, entryPath)));
    await assertFails(
      setDoc(doc(dbAlice, 'users/alice/encrypted_entries/otro__abc'), { payload: 'x' })
    );
    await assertFails(
      setDoc(doc(dbBob, 'users/alice/encrypted_entries/sombra__def456'), { payload: 'x' })
    );
    await assertFails(
      setDoc(doc(dbAnon, 'users/alice/encrypted_entries/sombra__abc123'), { payload: 'x' })
    );

    // Owner can read own data; another user and anonymous cannot.
    await assertSucceeds(getDoc(doc(dbAlice, 'users/alice/sealed_meta/main')));
    await assertSucceeds(getDoc(doc(dbAlice, 'users/alice/encrypted_entries/sombra__abc123')));
    await assertFails(getDoc(doc(dbBob, 'users/alice/sealed_meta/main')));
    await assertFails(getDoc(doc(dbBob, 'users/alice/encrypted_entries/sombra__abc123')));
    await assertFails(getDoc(doc(dbAnon, 'users/alice/sealed_meta/main')));

    // Unrelated paths are denied.
    await assertFails(setDoc(doc(dbAlice, 'public/anything'), { payload: 'x' }));
    await assertFails(getDoc(doc(dbAlice, 'public/anything')));

    console.log('Firestore rules tests passed');
  } finally {
    await env.cleanup();
  }
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
