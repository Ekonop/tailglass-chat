import { initializeApp } from "firebase/app";
import {
  browserPopupRedirectResolver,
  browserSessionPersistence,
  getRedirectResult,
  GithubAuthProvider,
  GoogleAuthProvider,
  initializeAuth,
  signInWithRedirect,
  signOut,
} from "firebase/auth";

const projectId = import.meta.env.VITE_FIREBASE_PROJECT_ID;
// Use Firebase's auth helper origin rather than proxying it through Vercel.
// The app sets COOP/COEP headers, which can break Firebase's redirect helper.
const authDomain = import.meta.env.VITE_FIREBASE_AUTH_DOMAIN || `${projectId}.firebaseapp.com`;

const auth = initializeAuth(initializeApp({
  apiKey: import.meta.env.VITE_FIREBASE_API_KEY,
  appId: import.meta.env.VITE_FIREBASE_APP_ID,
  projectId,
  authDomain,
}), {
  persistence: browserSessionPersistence,
  popupRedirectResolver: browserPopupRedirectResolver,
});

export function beginSignIn(provider) {
  return signInWithRedirect(auth, provider === "github" ? new GithubAuthProvider() : new GoogleAuthProvider());
}

export async function resumeSignIn() {
  const result = await getRedirectResult(auth);
  return result?.user ?? null;
}

export function endProviderSession() {
  return signOut(auth);
}
