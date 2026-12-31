const {chromium}=require('playwright');const http=require('http'),fs=require('fs'),path=require('path');
// Essai de la page de la fenêtre dans Chromium, avec la vraie règle de sécurité (CSP) et un
// faux Tauri : node scripts/dev/essai-fenetre.js [dossier des captures]
const R=path.resolve(__dirname,'../../apps/embryon-ui/ui');
const SORTIE=process.argv[2];
let echecs=0;
const csp=JSON.parse(fs.readFileSync(R+'/../tauri.conf.json')).app.security.csp;
const T={'.js':'text/javascript','.css':'text/css','.html':'text/html'};
http.createServer((q,r)=>{const f=R+(q.url==='/'?'/index.html':q.url);if(!fs.existsSync(f)){r.writeHead(404);return r.end()}
 r.writeHead(200,{'content-type':T[path.extname(f)]||'application/octet-stream','content-security-policy':csp});r.end(fs.readFileSync(f))}).listen(8123,async()=>{
 const b=await chromium.launch();const p=await b.newPage({viewport:{width:1000,height:700}});const errs=[];
 p.on('pageerror',e=>errs.push(e.message));
 // Le refus du réseau à une page posée dans la discussion est voulu.
 p.on('console',m=>m.type()==='error'&&!m.text().includes('localhost:8123')&&errs.push(m.text()));
 await p.addInitScript(()=>{window.L={};window.S=[];window.__TAURI__={core:{convertFileSrc:(f,p)=>'http://'+p+'.localhost/'+encodeURIComponent(f),invoke:async(c,a)=>{S.push([c,a]);return c==='capteurs_etat'||c==='accessoires'?[]:c==='reglages_lire'?window.R:null}},event:{listen:async(n,f)=>{(L[n]??=[]).push(f)}}};
  window.ev=(e,n='embryon')=>(L[n]||[]).forEach(f=>f({payload:e}))});
 await p.goto('http://localhost:8123/');
 const ok=(c,m)=>{if(!c)echecs++;console.log(c?'ok  ':'ECHEC',m)};
 const photo=async n=>{if(SORTIE)await p.screenshot({path:path.join(SORTIE,n+'.png')})};
 // --- une image seulement décrite n'apparaît pas pendant l'écriture
 const cache=await p.evaluate(async()=>{const d=document.createElement('div');Texte.ecrire(d,'[image : une lumière]\n\nBonjour.',()=>false,()=>{});await new Promise(f=>setTimeout(f,400));return d.innerText||d.textContent});ok(cache.includes('Bonjour')&&!cache.includes('lumière'),'image seulement décrite : cachée');
 {const n=await p.evaluate(async()=>{const d=document.createElement('div');Texte.ecrire(d,'Voilà.\n\n[Note : son coupé en deux.]',()=>false,()=>{});await new Promise(f=>setTimeout(f,400));return d.textContent});ok(n.includes('Voilà')&&!n.includes('Note'),'note pour elle-même : cachée');}
 const rendu=t=>p.evaluate(async t=>{const d=document.createElement('div');Texte.ecrire(d,t,()=>false,()=>{});await new Promise(f=>setTimeout(f,400));return d.innerHTML},t);
 {const h=await rendu('Bonjour. ![une lumière bleue](lumiere.png) Oui ![un soleil](☀️) et ![un phare](https://exemple.fr/a.png)');ok(!h.includes('lumière')&&!h.includes('[image')&&h.includes('icone')&&!h.includes('exemple.fr'),'fichier inventé et image du web cachés, symbole montré');
  const f=await p.evaluate(()=>{const d=document.createElement('div');Texte.finir(d,'![un phare](https://exemple.fr/a.png)');return d.innerHTML});ok(f.includes('href="https://exemple.fr/a.png"'),'image du web gardée à la fin : en lien');}
 ok(!(await rendu('Bonjour. ![une lumi')).includes('lumi'),'image pas finie d\'écrire : cachée');
 // --- naissance : demandée ici, annulable, et le premier lancement prépare la première
 const demande=()=>p.evaluate(()=>S.findLast(s=>s[0]==='agent_send')?.[1].request);
 await p.evaluate(()=>ev({type:'status',vault_exists:false}));ok(await p.isHidden('#lien-naissance'),'premier lancement : pas de nouvelle naissance');
 await p.fill('#mdp','motdepasse');await p.fill('#mdp2','motdepasse');await p.keyboard.press('Enter');ok((await demande()).naissance===true,'coffre neuf : elle va naître');
 await p.evaluate(()=>{ev({type:'error',message:''});ev({type:'status',vault_exists:true})});await p.click('#lien-naissance');
 ok((await p.innerText('#verrou-texte')).includes('gardée entière')&&await p.isHidden('#lien-secours'),'nouvelle naissance expliquée');await photo('naissance');
 await p.click('#lien-naissance');ok((await p.innerText('#btn-verrou'))==='Ouvrir','annulée');
 await p.click('#lien-naissance');ok(!(await p.isChecked('#oublier')),'effacer n\'est jamais coché d\'avance');await p.fill('#mdp','motdepasse');await p.keyboard.press('Enter');ok(await p.evaluate(()=>{const r=S.at(-1)[1].request;return r.type==='nouvelle_naissance'&&r.oublier===false}),'nouvelle naissance demandée');
 await p.evaluate(()=>ev({type:'error',message:'x'}));await p.check('#oublier');await p.keyboard.press('Tab');await p.click('#btn-verrou');ok((await demande()).oublier===true,'effacement demandé');
 await p.evaluate(()=>{S.length=0;ev({type:'status',vault_exists:true});ev({type:'unlocked',recovery_code:null});ev({type:'ready',model:'m',vision:true,embeddings:true})});
 await p.fill('#message','Un');await p.keyboard.press('Enter');
 ok(!(await p.isDisabled('#message'))&&await p.isVisible('#btn-stop'),'saisie ouverte et Stop visible');
 await p.fill('#message','Deux');await p.keyboard.press('Enter');
 await p.evaluate(()=>ev({type:'requete',texte:'Trois',id:2**40+1},'voix'));
 const an=(id,text,i=false)=>({type:'answer',id,text,gen_tps:1,prompt_tps:1,ctx_used:1,ctx_max:9,memories_used:0,extracts_used:0,question:'q',expert:null,interrompue:i});
 await p.evaluate(()=>{ev({type:'debut',id:1});ev({type:'reflexion'})});await photo('a');
 ok(await p.locator('.reflechit').count()===1,'réfléchit');
 await p.evaluate(a=>{ev({type:'token',text:'R1'});ev(a);ev({type:'debut',id:2});ev({type:'token',text:'R2 partiel'})},an(1,'R1'));
 await p.keyboard.press('Escape');ok(await p.evaluate(()=>S.some(s=>s[0]==='agent_stop')),'Échap arrête');
 await p.evaluate(a=>{ev(a);ev({type:'debut',id:2**40+1});ev({type:'echec',id:2**40+1,message:'oups'})},an(2,'R2 partiel',true));
 const t=await p.locator('#fil .bulle').allInnerTexts();console.log(t);
 ok(await p.isHidden('#btn-stop')&&await p.locator('.curseur').count()===0,'tout est rendu');
 // --- Embryon intervient pendant qu'il écrit
 const lus=()=>p.evaluate(()=>S.filter(s=>s[0]==='agent_send'&&s[1].request.type==='brouillon').map(s=>s[1].request.texte));
 await p.locator('#message').pressSequentially('un deux trois');await p.waitForTimeout(1100);ok((await lus()).length===0,'message court : pas lu');
 const debut='un deux trois quatre cinq six sept huit neuf dix onze douze treize quatorze quinze seize';
 await p.fill('#message',debut);await p.waitForTimeout(1100);ok((await lus()).join()===debut,'long message lu avant l\'envoi');
 const juges=()=>p.evaluate(()=>S.filter(s=>s[0]==='agent_send'&&s[1].request.type==='brouillon'&&s[1].request.texte&&!s[1].request.lire).length);
 ok(await juges()===0,'respiration : lu sans se demander s\'il faut intervenir');await p.waitForTimeout(1700);ok(await juges()===1,'vraie pause : elle se le demande');
 await p.fill('#message',debut+' et encore neuf mots de plus pour finir ma phrase.');await p.waitForTimeout(1100);ok(await juges()===2,'phrase finie : elle se le demande aussitôt');await p.fill('#message',debut);
 await p.evaluate(()=>ev({type:'intervention',texte:'Attends, c\'est l\'inverse.',voix:false}));await photo('intervention');
 ok(await p.isVisible('#intervention')&&await p.inputValue('#message')===debut,'elle intervient sans toucher au texte');
 await p.evaluate(()=>ev({type:'chaleur',etat:'ralentie'}));ok((await p.innerText('#bandeau-chaleur')).includes('ralentis'),'carte trop chaude : elle dit qu\'elle ralentit');await photo('chaleur');
 await p.evaluate(()=>ev({type:'chaleur',etat:'illisible'}));ok((await p.innerText('#bandeau-chaleur')).includes('plus à lire'),'température perdue : elle le dit');
 await p.evaluate(()=>ev({type:'chaleur',etat:'normale'}));ok(await p.isHidden('#bandeau-chaleur'),'vitesse normale : avertissement retiré');
 {const n=(await lus()).length;await p.locator('#message').press('End');await p.locator('#message').pressSequentially(' mot'.repeat(60),{delay:5});const l=(await lus()).slice(n);
  ok(l.length>=2&&l.every(t=>/\s$/.test(t)),'écrit sans respirer : lu quand même, par mots entiers');}
 await p.fill('#message','');ok(await p.isHidden('#intervention')&&(await lus()).at(-1)==='','message abandonné');
 ok((await p.evaluate(()=>S.filter(s=>s[0]==='agent_send'&&s[1].request.type==='send').map(s=>s[1].request.id))).join()==='1,2','numéros');
 ok(await p.evaluate(async()=>{const c=document.createElement('canvas');c.getContext('2d');const s=c.captureStream(10),m=new MediaRecorder(s),d=[];m.ondataavailable=e=>d.push(e.data);m.start();const x=setInterval(()=>c.getContext('2d').fillRect(0,0,Math.random()*99,9),30);await new Promise(r=>setTimeout(r,600));m.stop();await new Promise(r=>m.onstop=r);clearInterval(x);
  const u=new Uint8Array(await new Blob(d).arrayBuffer());let z='';u.forEach(c=>z+=String.fromCharCode(c));ev({donnees:btoa(z),mime:'video/webm',titre:'t',secondes:1},'creation');await new Promise(r=>setTimeout(r,800));return document.querySelector('video').readyState>=2}),'vidéo affichée');
 // --- création : avancement, annulation, vrai fichier, puis Embryon la regarde
 await p.evaluate(()=>{ev({numero:7,titre:'un chat'},'creation_debut');ev({numero:7,faites:3,total:8},'creation_avance')});
 ok(await p.locator('.creation-en-cours progress').evaluate(e=>e.value===3&&e.max===8),'avancement de la création');await photo('creation');
 await p.locator('.creation-en-cours button').click();ok((await p.evaluate(()=>S.at(-1)))[1].numero===7,'annuler la création');
 await p.evaluate(()=>ev({numero:7,titre:'un chat',annulee:true},'creation_erreur'));ok(await p.locator('.creation-en-cours').count()===0,'création rangée');
 await p.evaluate(()=>{ev({numero:8,titre:'un lion',donnees:'',mime:'image/png',secondes:1,fichier:'documents/un lion.png'},'creation');ev({type:'suite',id:2**50+1});ev({type:'token',text:'Le lion est là.'})});
 await p.locator('.image-creee button',{hasText:'Dossier'}).click();ok((await p.evaluate(()=>S.at(-1)))[1].fichier==='documents/un lion.png','ouvrir son dossier');
 await p.waitForTimeout(300);ok((await p.locator('.curseur').innerText()).includes('lion'),'elle commente sa création');
 await p.evaluate(a=>ev(a),an(2**50+1,'Le lion est là.'));ok(await p.isHidden('#btn-stop'),'commentaire fini');

 // --- un outil qui dure
 await p.evaluate(()=>ev({type:'tool_call',name:'chercher_web',args:{requete:'x'}}));const ligne=p.locator('.bulle.outil').last();
 await p.waitForTimeout(6200);ok(/… \([56] s\)$/.test(await ligne.innerText()),'durée d\'un outil lent');
 await p.evaluate(()=>ev({type:'tool_done',name:'chercher_web',ok:true,resume:''}));await p.waitForTimeout(1200);
 ok(!/…|\(/.test(await ligne.innerText()),'outil fini, durée retirée');await p.click('#nav-fermer');

 // --- mise en forme
 const F='```',md='# Titre\n\nUn **gras**, `x<y`, [lien](https://exemple.fr) et <img src=x onerror=alert(1)> <script>alert(2)</script>\n\n- a\n- b\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n'+F+'python\ndef f(x):\n    return x  # double\n'+F+'\n\n![p](https://pub.fr/a.png) [piège](javascript:alert(1))';
 await p.fill('#message','Trois');await p.keyboard.press('Enter');
 await p.evaluate(([m,a])=>{ev({type:'debut',id:3});for(const c of m)ev({type:'token',text:c});},[md]);await p.waitForTimeout(300);
 ok(await p.locator('.curseur .code-cadre').count()===1,'mis en forme pendant l\'écriture');
 await p.evaluate(a=>ev(a),an(3,md));const der=p.locator('.bulle.embryon').filter({hasText:'Titre'});
 ok(await der.locator('h1').count()===1&&await der.locator('td').count()===2&&await der.locator('li').count()===2,'titres, tableau, liste');
 ok(await der.locator('img,script').count()===0&&(await der.innerText()).includes('<script>'),'HTML montré, jamais exécuté');
 ok(await der.locator('.hljs-keyword').count()>0,'code en couleurs');
 ok(await der.evaluate(e=>![...e.querySelectorAll('a')].some(a=>/^javascript/.test(a.getAttribute('href')||''))),'pas de lien javascript');
 await p.context().grantPermissions(['clipboard-read','clipboard-write']);
 await der.locator('.code-tete .copier').click();ok((await p.evaluate(()=>navigator.clipboard.readText()))==='def f(x):\n    return x  # double\n','copier le code');
 await der.locator('a',{hasText:'lien'}).first().click();ok((await p.evaluate(()=>S.findLast(s=>s[0]==='navigateur_aller')?.[1].url))==='https://exemple.fr'&&p.url()==='http://localhost:8123/','lien dans le navigateur d\'Embryon');
 await p.click('#nav-fermer');await photo('c');
 // --- images dans la réponse : icônes et dessins, montrés pendant l'écriture
 const svg='<svg viewBox="0 0 200 100"><title>Une colline</title><defs><linearGradient id="body"><stop stop-color="#6ea8ff"/><stop offset="1" stop-color="#ffd68c"/></linearGradient></defs><image href="http://localhost:8123/fuite.png" width="9" height="9"/><script>window.PIEGE=1</script><rect width="200" height="100" rx="8" fill="url(#body)" onclick="window.PIEGE=1"/>\n\n<path d="M0 90 Q100 10 200 90Z" fill="#4cd28a"/><text x="60" y="60">Colline</text></svg>';
 await p.fill('#message','Dessine');await p.keyboard.press('Enter');
 const idD=await p.evaluate(()=>numero),dessin=p.locator('.bulle.embryon').last();
 await p.evaluate(([id,m])=>{ev({type:'debut',id});ev({type:'token',text:m})},[idD,'Beau temps ![un soleil](☀️)\n\n'+F+'svg\n'+svg.slice(0,560)]);await p.waitForTimeout(400);
 ok(await dessin.locator('.icone').getAttribute('aria-label')==='un soleil'&&await dessin.locator('.dessin img').evaluate(i=>i.complete&&i.naturalWidth===200&&(i.marque=1)),'icône, et dessin visible avant d\'être fini');
 await p.evaluate(([a,m])=>ev({...a,text:m}),[an(idD,''),'Beau temps ![un soleil](☀️)\n\n'+F+'svg\n'+svg+'\n'+F+'\n\nVoilà.']);await p.waitForTimeout(200);
 ok(await dessin.locator('.dessin img').evaluate(i=>i.marque===1&&i.naturalWidth===200&&i.alt==='Une colline'&&!/script|onclick|fuite/.test(decodeURIComponent(i.src))),'dessin fini sur place, sans script ni adresse');
 ok(await p.evaluate(()=>!window.PIEGE)&&await dessin.locator('details .copier').count()===1&&(await dessin.innerText()).includes('Voilà.'),'code du dessin à portée, rien d\'exécuté');
 await photo('dessin');
 ok(await p.evaluate(()=>{const e=document.createElement('div');Texte.formater(e,'Avant\n\n<svg viewBox="0 0 24 24">\n\n<circle r="9"/>\n</svg>\n\nAprès ![x](https://pub.fr/a.png)');const i=e.querySelector('.dessin img');Texte.formater(e,'```svg\nrien\n```');return i&&i.width===160&&!e.querySelector('.dessin')&&!!e.querySelector('.code-cadre')}),'dessin sans bloc de code ; dessin raté montré comme du code');
 // --- réponse longue : temps de rendu
 const long=(md+'\n\n').repeat(40);const ms=await p.evaluate(async m=>{const t0=performance.now();const el=document.createElement('div');Texte.formater(el,m);return performance.now()-t0},long);console.log('rendu de',long.length,'caractères :',ms.toFixed(0),'ms');
 // --- défilement respecté
 await p.evaluate(()=>{$('fil').scrollTop=0;bulle('info','x')});ok(await p.evaluate(()=>$('fil').scrollTop===0||$('fil').scrollHeight-$('fil').clientHeight<80),'ne saute pas en bas');
 // --- historique
 await p.click('#btn-historique');const c=(id,titre,fin)=>({id,titre,debut:fin,fin,messages:4});
 await p.evaluate(x=>ev(x),{type:'conversations',courante:2,items:[c(2,'Ampli à lampes','2026-12-25T18:00:00+01:00'),c(1,'Bac à sable','2026-12-24T10:00:00+01:00')]});
 await photo('d');ok(await p.locator('#liste-historique .effacer').count()===1,'la conversation ouverte ne s\'efface pas');
 await p.click('#liste-historique .effacer');ok(!(await p.evaluate(()=>S.some(s=>s[1]?.request?.type==='delete_conversation'))),'un clic ne suffit pas');
 await p.click('#liste-historique .effacer');ok(await p.evaluate(()=>S.some(s=>s[1]?.request?.type==='delete_conversation')),'second clic : effacée');
 await p.locator('.conversation').nth(1).click();ok(await p.evaluate(()=>S.findLast(s=>s[0]==='agent_send')[1].request.id===1),'rouvrir');
 await p.evaluate(()=>ev({type:'conversation',id:1,messages:[{role:'user',content:'Bonjour'},{role:'assistant',content:'**Salut**'}]}));
 ok(await p.locator('#fil .bulle').count()===2&&await p.locator('#fil strong').count()===1,'conversation affichée');
 // --- savoir, réglages
 await p.click('#btn-savoir');await p.evaluate(()=>ev({type:'savoir',charte:'# Charte\n\nCurieuse.',experts:[],documents:[{id:1,title:'notice.pdf',added_at:'2026-12-25T10:00:00+01:00'}],taches:[{id:4,consigne:'Surveille llama.cpp',prochaine:'2026-12-26 10:00'}]}));await photo('e');
 await p.keyboard.press('Escape');ok(await p.isHidden('#panneau-savoir')&&await p.evaluate(()=>document.activeElement.id==='btn-savoir'),'Échap ferme et rend le clavier');
 await p.evaluate(()=>{R=[{cle:'core.reflexion',nom:'Réflexion',aide:'Plus.',valeur:2048,forme:{genre:'choix',choix:[[0,'jamais'],[2048,'normale']]}},{cle:'avatar.actif',nom:'Lumière',aide:'',valeur:true,forme:{genre:'oui'}},{cle:'evolution.nuit_debut',nom:'Début',aide:'',valeur:1,forme:{genre:'entier',min:0,max:23}}]});
 await p.click('#btn-reglages');await p.waitForSelector('.reglage');await p.selectOption('.reglage select','0');ok(JSON.stringify(await p.evaluate(()=>S.findLast(s=>s[0]==='reglages_changer')[1]))==='{"cle":"core.reflexion","valeur":0}','réglage envoyé');await photo('f');await p.keyboard.press('Escape');
 // --- pièces jointes
 await p.setInputFiles('#fichier-image',{name:'a.png',mimeType:'image/png',buffer:Buffer.from([1,2,3])});await p.waitForSelector('#piece-jointe',{state:'visible'});await p.fill('#message','img');await p.keyboard.press('Enter');
 ok((await p.evaluate(()=>S.findLast(s=>s[1]?.request?.type==='send')[1].request.image))==='AQID','image en base64');
 await photo('b');
 // --- éléments posés dans la discussion
 await p.route('http://embryon-cadre.localhost/**',r=>r.fulfill({contentType:'text/html; charset=utf-8',headers:{'content-security-policy':fs.readFileSync(R+'/../src/affichage.rs','utf8').match(/const CSP: &str = "([\s\S]+?)";/)[1].replace(/\\\n\s*/g,'')},
  body:'<button id=b onclick="this.textContent=\'marche\'">essai</button><script>let r=[];try{parent.document;r.push("fenêtre lue")}catch{};window.fini=fetch("http://localhost:8123/").then(()=>r.push("réseau")).catch(()=>{}).then(()=>r)</script>'}));
 const pose=e=>p.evaluate(e=>ev(e,'affichage'),e);
 await pose({id:'p',genre:'progression',titre:'Recherche',contenu:'{"etapes":[{"nom":"Lire","etat":"fait"},{"nom":"Trier","etat":"en_cours"}]}',langage:'',fichier:null});
 await pose({id:'d',genre:'document',titre:'Bilan',contenu:'## Bilan\n\n$x^2$',langage:'md',fichier:'documents/Bilan.md'});
 await pose({id:'l',genre:'libre',titre:'Horloge',contenu:'x',langage:'html',fichier:'documents/Horloge.html'});
 await pose({id:'c',genre:'code',titre:'Calcul',contenu:'print(1)',langage:'py',fichier:'documents/Calcul.py'});
 ok(await p.locator('.carte-element').count()===4&&(await p.locator('.avancement').innerText()).includes('50 %'),'quatre éléments posés');
 await pose({id:'p',genre:'progression',titre:'Recherche',contenu:'{"pourcent":80,"note":"presque"}',langage:'',fichier:null});
 ok(await p.locator('.carte-element').count()===4&&(await p.locator('.avancement').innerText()).includes('80 %'),'barre mise à jour sur place');
 const cadre=p.frames().find(f=>f.url().startsWith('http://embryon-cadre'));await cadre.click('#b');
 ok(await cadre.innerText('#b')==='marche','la page posée fonctionne');ok((await cadre.evaluate(()=>window.fini)).length===0,'elle n\'atteint ni la fenêtre ni le réseau');
 await p.locator('.carte-element.genre-document').getByText('PDF').click();ok((await p.evaluate(()=>S.findLast(s=>s[0]==='element_pdf')?.[1].fichier))==='documents/Bilan.md','PDF demandé');
 await p.evaluate(()=>$('fil').scrollTop=$('fil').scrollHeight);await photo('elements');
 ok(await p.evaluate(()=>{const e=document.createElement('div');Texte.formater(e,'Soit $\\frac{a}{b}$ et $\\rightarrow$, mais 5 $ et 10 $.\n\n$$\\sum_i x_i$$\n\n\\(y\\)');return e.querySelectorAll('math').length===4&&e.textContent.includes('5 $ et 10 $')}),'formules');
 await p.setViewportSize({width:760,height:520});ok(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth&&[...document.querySelectorAll('header button')].every(b=>b.getBoundingClientRect().right<=innerWidth)),'en-tête entier sur une petite fenêtre');await photo('petite');await p.setViewportSize({width:1000,height:700});
 // --- voix
 const voix=e=>p.evaluate(e=>ev(e,'voix'),e),dernier=()=>p.evaluate(()=>S.at(-1)[0]);
 await voix({type:'pret',micro:'m',sortie:'s',empreinte:false});ok((await p.innerText('#bandeau-voix')).includes('Réveille-toi Embryon'),'on voit qu\'elle dort et comment la réveiller');await photo('voix-veille');
 await voix({type:'endormie'});ok(await p.locator('#bandeau-voix.appel').count()===1,'elle réagit quand on lui parle pendant sa veille');
 await p.click('#bandeau-action');ok(await dernier()==='voix_reveiller','réveil d\'un clic');
 await voix({type:'eveillee'});ok(await p.isHidden('#bandeau-voix'),'éveillée : bandeau rangé');
 await p.evaluate(()=>{attendues.clear();actualiserSaisie()});await voix({type:'parle',oui:true});ok(await p.isVisible('#btn-stop'),'Stop visible tant qu\'elle parle');
 // Un autre appel (minuterie de la page) peut suivre celui-ci : on le cherche parmi les nouveaux.
 const avant=await p.evaluate(()=>S.length);await p.keyboard.press('Escape');ok(await p.evaluate(n=>S.slice(n).some(s=>s[0]==='agent_stop'),avant),'Échap coupe la voix');
 await voix({type:'parle',oui:false});ok(await p.isHidden('#btn-stop'),'Stop rangé quand elle se tait');
 await p.getByText('Lui apprendre ma voix').click();ok(await dernier()==='voix_empreinte','enregistrer sa voix');
 await voix({type:'empreinte',numero:2,total:5,phrase:'Le soleil se lève.',refaire:true});ok((await p.innerText('#bandeau-voix')).includes('2 sur 5'),'phrase à lire');await photo('voix-lecture');
 await voix({type:'empreinte_faite',coherence:0.9});ok((await p.innerText('#bandeau-voix')).includes('Je dors'),'voix enregistrée');await voix({type:'eveillee'});
 await voix({type:'empreinte_faite',coherence:0.8});ok(await p.isHidden('#bandeau-voix')&&await p.getByText('en t\'écoutant').count()===1,'voix apprise en l\'écoutant, sans la rendormir');
 await p.evaluate(()=>ev({type:'naissance',phase:'a_naitre'}));ok(await p.getAttribute('#message','placeholder')==='Réveille-toi Embryon','elle attend son réveil');
 const lire=()=>p.getByText('Lui apprendre ma voix').count(),nb=await lire();await voix({type:'pret',micro:'m',sortie:'s',empreinte:false});ok(await lire()===nb,'pas de phrases à lire pour une naissance');
 await p.evaluate(()=>ev({type:'naissance',phase:'decouvre'}));ok((await p.getAttribute('#message','placeholder')).startsWith('Écris'),'éveillée');await voix({type:'eveillee'});
 // --- verrou d'absence
 await p.evaluate(()=>{window.__TAURI__.core;ev(true,'verrou')});
 ok(await p.isVisible('#mdp')&&await p.isHidden('#mdp2')&&await p.isHidden('#ecran-chat'),'verrouillée : rien de visible');
 await p.evaluate(a=>ev(a),an(9,'secret'));ok(await p.isHidden('#ecran-chat'),'une réponse ne rouvre pas');
 await photo('g');
 await p.fill('#mdp','mauvais');await p.keyboard.press('Enter');await p.waitForTimeout(50);
 ok((await p.innerText('#verrou-erreur')).includes('incorrect')&&(await p.inputValue('#mdp'))==='','mauvais mot de passe');
 await p.evaluate(()=>ev(false,'verrou'));ok(await p.isVisible('#ecran-chat')&&await p.isHidden('#ecran-verrou'),'rouverte');
 console.log('erreurs',errs);await b.close();process.exit(echecs||errs.length?1:0)});
