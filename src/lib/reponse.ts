// lib/reponse.ts — la réponse du serveur est-elle arrivée ?
//
// Un appel échoue de deux façons, et une écriture ne les confond pas (E1) :
//   - le serveur a REFUSÉ : il dit pourquoi, rien n'est écrit ;
//   - sa réponse n'est PAS ARRIVÉE (câble, Wi-Fi, serveur arrêté au milieu) :
//     le geste est peut-être fait, l'écran n'en sait rien.
// `pont.ts` rejette avec une chaîne : ces phrases-ci sont la marque.
//
// Pur, sans import : vérifié par `envoiVente.test.ts`.

const DEBUTS = ["Serveur injoignable (", "Réponse du serveur coupée", "Erreur serveur ("];

export const serveurInjoignable = (adresse: string): string =>
  `${DEBUTS[0]}${adresse}). Vérifier le réseau et que Gescom Serveur est démarré sur le poste principal.`;
export const REPONSE_COUPEE = `${DEBUTS[1]} avant la fin. Vérifier le réseau.`;
export const erreurServeur = (statut: number): string => `${DEBUTS[2]}${statut}).`;

/** Vrai si l'on ne sait pas ce que le serveur a fait. */
export function reponsePerdue(e: unknown): boolean {
  const texte = String(e);
  return DEBUTS.some(d => texte.startsWith(d));
}

/** Seule la dernière demande a le droit d'écrire l'écran : une réponse
 *  périmée qui arrive après effacerait la bonne (H6, H7, H9). */
export function creerTour(): () => () => boolean {
  let dernier = 0;
  return () => {
    const moi = ++dernier;
    return () => moi === dernier;
  };
}
