use aho_corasick::{AhoCorasick, MatchKind};
use regex::Regex;
use std::sync::LazyLock;

/// A subject that the wording of an email is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Cue {
    /// a sign-in or confirmation code
    Code,
    /// an account security notice
    Security,
    /// an order or delivery notice
    Order,
    /// a bill, receipt or payment notice
    Money,
    /// a booking or appointment notice
    Booking,
    /// a notice about your account
    Account,
    /// a notice from a work tool
    Project,
    /// a notice about your request or application
    CaseRecord,
    /// a notice that affects you
    Announcement,
    /// an automatic away reply
    AwayReply,
    /// a calendar invitation or answer
    CalendarReply,
    /// says it was sent automatically
    AutomatedNotice,
    /// an offer or promotion
    Offer,
    /// a basket reminder
    Basket,
    /// an issue of a newsletter or digest
    Issue,
    /// an event promotion
    Invitation,
    /// sent to subscribers
    Subscription,
    /// asks for feedback
    Opinion,
    /// asks you something directly
    Question,
    /// written in a personal way
    Familiar,
    /// written in the first person
    FirstPerson,
    /// a person's message sent through a service
    Relayed,
    /// written to a group
    Crowd,
    /// has a date to act by
    Deadline,
    /// asks you to act
    Demand,
    /// says you do not need to act
    Settled,
    /// about a document to keep
    Paper,
    /// has something attached
    Attached,
}

impl Cue {
    pub(crate) const ALL: [Self; 28] = [
        Self::Code,
        Self::Security,
        Self::Order,
        Self::Money,
        Self::Booking,
        Self::Account,
        Self::Project,
        Self::CaseRecord,
        Self::Announcement,
        Self::AwayReply,
        Self::CalendarReply,
        Self::AutomatedNotice,
        Self::Offer,
        Self::Basket,
        Self::Issue,
        Self::Invitation,
        Self::Subscription,
        Self::Opinion,
        Self::Question,
        Self::Familiar,
        Self::FirstPerson,
        Self::Relayed,
        Self::Crowd,
        Self::Deadline,
        Self::Demand,
        Self::Settled,
        Self::Paper,
        Self::Attached,
    ];

    pub(crate) const fn reason(self) -> &'static str {
        match self {
            Self::Code => "a sign-in or confirmation code",
            Self::Security => "an account security notice",
            Self::Order => "an order or delivery notice",
            Self::Money => "a bill, receipt or payment notice",
            Self::Booking => "a booking or appointment notice",
            Self::Account => "a notice about your account",
            Self::Project => "a notice from a work tool",
            Self::CaseRecord => "a notice about your request or application",
            Self::Announcement => "a notice that affects you",
            Self::AwayReply => "an automatic away reply",
            Self::CalendarReply => "a calendar invitation or answer",
            Self::AutomatedNotice => "says it was sent automatically",
            Self::Offer => "an offer or promotion",
            Self::Basket => "a basket reminder",
            Self::Issue => "an issue of a newsletter or digest",
            Self::Invitation => "an event promotion",
            Self::Subscription => "sent to subscribers",
            Self::Opinion => "asks for feedback",
            Self::Question => "asks you something directly",
            Self::Familiar => "written in a personal way",
            Self::FirstPerson => "written in the first person",
            Self::Relayed => "a person's message sent through a service",
            Self::Crowd => "written to a group",
            Self::Deadline => "has a date to act by",
            Self::Demand => "asks you to act",
            Self::Settled => "says you do not need to act",
            Self::Paper => "about a document to keep",
            Self::Attached => "has something attached",
        }
    }

    const fn phrases(self) -> &'static str {
        match self {
            Self::Code => {
                "verification code|security code|one-time code|one-time password|one time passcode|\
                 one-time passcode|sign-in code|login code|log-in code|confirmation code|\
                 your code is|passcode is|confirm your email|verify your email|verify your address|\
                 reset your password|password reset|magic link|sign-in link|login link|\
                 activate your account|bestätigungscode|anmeldecode|sicherheitscode|\
                 passwort zurücksetzen|e-mail-adresse bestätigen|code de vérification|\
                 code de sécurité|code de connexion|réinitialiser votre mot de passe|\
                 confirmez votre adresse|código de verificación|código de seguridad|\
                 restablecer tu contraseña|restablecer su contraseña|confirma tu correo|\
                 código de verificação|código de segurança|redefinir sua senha|confirme o seu e-mail|\
                 verificatiecode|inlogcode|wachtwoord opnieuw|bevestig je e-mail|codice di verifica|\
                 reimposta la password|verifieringskod|verifikasiekode|eenmalige pin|認証コード|確認コード|\
                 ワンタイム|パスワードの再設定|验证码"
            }
            Self::Security => {
                "new sign-in|new login|new device|signed in from|sign-in attempt|login attempt|\
                 unusual activity|suspicious activity|unrecognised device|unrecognized device|\
                 was this you|if this wasn't you|if this was not you|password was changed|\
                 password has been changed|two-step verification|two-factor authentication|\
                 recovery email|security alert|neue anmeldung|neues gerät|nouvelle connexion|\
                 nouvel appareil|nuevo inicio de sesión|nuevo dispositivo|novo acesso|\
                 novo dispositivo|nieuwe aanmelding|nieuw apparaat|nuwe aanmelding|新しいログイン|ログインがありました"
            }
            Self::Order => {
                "order number|order no|order id|order ref|your order|order confirmation|\
                 order confirmed|order summary|has shipped|has been shipped|been dispatched|\
                 is on its way|out for delivery|has been delivered|was delivered|track your|\
                 tracking number|track parcel|ready for collection|ready to collect|delivery window|\
                 estimated delivery|your parcel|your package|your return|bestellnummer|\
                 ihre bestellung|deine bestellung|bestellbestätigung|versandt|zugestellt|ihr paket|\
                 dein paket|sendungsnummer|votre commande|ta commande|numéro de commande|expédié|\
                 votre colis|livraison prévue|tu pedido|su pedido|número de pedido|tu paquete|\
                 ha sido enviado|seu pedido|número do pedido|foi enviado|encomenda|je bestelling|\
                 uw bestelling|jou bestelling|bestelnummer|je pakket|uw pakket|verzonden|bezorgd|\
                 il tuo ordine|numero d'ordine|ご注文|注文番号|発送|お届け|配達"
            }
            Self::Money => {
                "invoice|receipt|payment received|payment confirmation|payment successful|\
                 payment failed|payment was declined|payment method|couldn't process|\
                 could not process your payment|we've received your payment|amount due|amount paid|\
                 total due|total paid|balance due|due date|direct debit|standing order|\
                 your statement|statement is ready|has been refunded|refund of|your refund|payout|\
                 payslip|card ending|transaction|you paid|you sent|you received a payment|vat|\
                 subtotal|rechnung|zahlung|quittung|kontoauszug|lastschrift|überweisung|facture|\
                 paiement|reçu de|prélèvement|remboursement|factura|recibo|pago|reembolso|fatura|\
                 pagamento|boleto|factuur|betaling|betaald|incasso|afschrift|faktuur|kwitansie|\
                 ricevuta|fattura|ご請求|領収|お支払い|ご利用明細|inkokhelo"
            }
            Self::Booking => {
                "has changed|departure|your visit|rendez-vous|votre rendez-vous|afspraak|cita|\
                 consulta|prenotazione|booking reference|booking confirmation|booking confirmed|\
                 booking number|your booking|your reservation|reservation number|\
                 reservation is confirmed|confirmation number|check-in opens|check in online|\
                 boarding pass|your flight|flight change|itinerary|your trip|your stay|\
                 your appointment|appointment reminder|appointment is confirmed|appointment has been|\
                 e-ticket|your tickets|gate change|platform change|ihre buchung|buchungsnummer|\
                 ihr termin|terminerinnerung|terminbestätigung|ihr flug|votre réservation|\
                 votre rendez-vous|votre vol|votre voyage|su reserva|tu reserva|su cita|tu cita|\
                 su vuelo|sua reserva|a sua consulta|sua consulta|seu voo|uw afspraak|je afspraak|\
                 jou afspraak|uw boeking|je boeking|jou bespreking|la tua prenotazione|ご予約|予約番号|ご搭乗"
            }
            Self::Account => {
                "welcome to|you're signed up|you are signed up|you have been subscribed|\
                 subscription notification|plan price|your plan price|renews|renewal|trial|\
                 your account|your subscription|your plan|your membership|your profile|your policy|\
                 your trial|trial ends|trial has ended|trial expires|renews on|will renew|auto-renew|\
                 price change|price of your|will expire|expires on|storage is almost full|\
                 storage is full|usage limit|updated our terms|updating our terms|terms of service|\
                 terms of use|privacy policy update|our privacy policy|changes to our|\
                 welcome to your|has been activated|has been cancelled|has been canceled|\
                 has been updated|has been renewed|scheduled maintenance|ihr konto|dein konto|\
                 ihr abonnement|dein abo|ihr vertrag|nutzungsbedingungen|votre compte|ton compte|\
                 votre abonnement|conditions générales|conditions d'utilisation|su cuenta|tu cuenta|\
                 tu suscripción|términos de servicio|sua conta|sua assinatura|termos de uso|\
                 uw account|je account|je abonnement|uw abonnement|jou rekening|algemene voorwaarden|\
                 il tuo account|アカウント|ご契約|利用規約|i-akhawunti"
            }
            Self::Project => {
                "replied to your|replied to you|responded to your|liked your|commented|new reply|\
                 shared with you|invited you to join|accepted your|requested access|\
                 awaiting moderation|requires approval|new message from|sent you a|pull request|\
                 merge request|merged|build failed|build passed|workflow run|pipeline|deployment|\
                 deploy succeeded|deploy failed|commented on|mentioned you|assigned to you|\
                 assigned you|requested your review|review requested|changed the status|moved this|\
                 shared a document|shared a file|shared a folder|shared an item|invited you to|\
                 invited you|replied to a comment|new comment|incident|resolved|alert triggered|\
                 backup completed|backup failed|certificate|uptime|unread notifications|view it on|\
                 view issue|open in|sent you a message|sent you a direct message|hat sie eingeladen|\
                 hat dich eingeladen|a partagé|vous a invité|ha compartido|te ha invitado|\
                 compartilhou|heeft gedeeld|heeft je uitgenodigd|共有しました|招待"
            }
            Self::CaseRecord => {
                "application received|received your application|thank you for applying|\
                 thanks for applying|your application|we have received your|we've received your|\
                 request has been received|received your request|ticket number|case number|\
                 reference number|your request|request #|ticket #|case #|we aim to respond|\
                 we will respond within|thank you for contacting|thanks for contacting|\
                 thank you for registering|registration confirmed|your registration|\
                 results are ready|your results|your prescription|ihre bewerbung|ihre anfrage|\
                 vorgangsnummer|votre candidature|votre demande|numéro de dossier|su solicitud|\
                 tu solicitud|sua candidatura|sua solicitação|uw aanvraag|je sollicitatie|お問い合わせ|受付番号"
            }
            Self::Announcement => {
                "changes to your|change to your|important information about|important notice|\
                 will be closed|is closed|are closed|closure|closed on|deadline|due by|no later than|\
                 action required|action needed|consent form|please complete|reminder:|final reminder|\
                 friendly reminder|policy change|new policy|road works|water supply|power outage|\
                 planned outage|service disruption|collection day|bin collection|\
                 wichtige information|frist|geschlossen|erinnerung|bleibt geschlossen|\
                 information importante|fermeture|date limite|rappel|aviso importante|recordatorio|\
                 fecha límite|cerrado|lembrete|prazo|encerrado|belangrijke informatie|herinnering|\
                 gesloten|uiterlijk|herinnering:|belangrike inligting|sperdatum|gesluit|promemoria|\
                 scadenza|påminnelse|重要なお知らせ|お知らせ|締め切り|締切"
            }
            Self::AwayReply => {
                "automatic reply|auto reply|auto-reply|autoreply|out of office|out of the office|\
                 automatische antwort|abwesenheitsnotiz|réponse automatique|absence du bureau|\
                 respuesta automática|fuera de la oficina|resposta automática|ausência do escritório|\
                 automatisch antwoord|afwezigheid|outomatiese antwoord|risposta automatica|autosvar|\
                 自動返信|不在"
            }
            Self::CalendarReply => {
                "accepted:|declined:|tentative:|tentatively accepted:|invitation:|\
                 updated invitation:|updated invitation with note:|canceled event:|cancelled event:|\
                 canceled:|new time proposed:|invitation from|zugesagt:|abgelehnt:|einladung:|\
                 abgesagt:|terminabsage:|accepté:|accepté :|refusé :|invitation :|annulé :|aceptado:|\
                 rechazado:|invitación:|cancelado:|aceito:|aceite:|convite:|geaccepteerd:|afgewezen:|\
                 uitnodiging:|geannuleerd:|accettato:|rifiutato:|invito:|aanvaar:|uitnodiging|承諾:|\
                 招待:|辞退:"
            }
            Self::AutomatedNotice => {
                "do not reply to this|don't reply to this|please do not reply|please don't reply|\
                 not monitored|unmonitored|unattended mailbox|automated message|automated email|\
                 automatically generated|automatic message|sent automatically|auto-generated|\
                 system-generated|this is an automatic|no-reply address|service message|\
                 service email|nicht auf diese e-mail|nicht auf diese mail|automatisch erstellt|\
                 automatisch generiert|automatische nachricht|ne pas répondre|message automatique|\
                 envoyé automatiquement|no responda|no respondas|mensaje automático|não responda|\
                 mensagem automática|niet beantwoorden|niet te beantwoorden|automatisch bericht|\
                 automatisch verzonden|moenie op hierdie|messaggio automatico|non rispondere|自動送信|\
                 自動配信|送信専用|返信いただけません|返信はできません"
            }
            Self::Offer => {
                "% off|percent off|save up to|save now|big savings|sale ends|sale is on|flash sale|\
                 summer sale|winter sale|clearance|discount code|promo code|use code|with code|\
                 coupon|voucher|limited time|limited-time|last chance|final hours|ends tonight|\
                 ends tomorrow|ends sunday|ends soon|while stocks last|don't miss|shop now|shop the|\
                 buy now|order now|free shipping|free delivery on|exclusive offer|special offer|\
                 members only|early access|black friday|cyber monday|new arrivals|just landed|\
                 back in stock|best sellers|bestsellers|gift guide|upgrade and save|upgrade today|\
                 get started for free|treat yourself|earn double|% rabatt|rabatt|jetzt shoppen|\
                 jetzt sichern|angebot|gutschein|nur noch|soldes|% de réduction|profitez|\
                 offre exclusive|code promo|derniers jours|je découvre|j'en profite|% de descuento|\
                 descuento|oferta|rebajas|compra ahora|aprovecha|% de desconto|desconto|promoção|\
                 aproveite|compre agora|frete grátis|% korting|korting|aanbieding|shop nu|bestel nu|\
                 laatste kans|afslag|spesiale aanbod|sconto|offerta|セール|割引|クーポン|期間限定|お得|今すぐ購入|\
                 isaphulelo"
            }
            Self::Basket => {
                "left in your basket|left in your cart|left something|your basket is|your cart is|\
                 still in your basket|still in your cart|still thinking|forgot something|\
                 complete your purchase|complete your order|items are waiting|warenkorb|votre panier|\
                 tu carrito|tu cesta|seu carrinho|je winkelmandje|je winkelwagen|カートに"
            }
            Self::Issue => {
                "your daily|your weekly|your monthly|bulletin|recap|this month|today's news|\
                 news from|notes from|subscribers|dear readers|dear reader|members' news|what's on|\
                 monthly update|weekly update|jobs you may like|new jobs|jobs for you|\
                 recommended for you|people you may know|posts you missed|trending|recapitulatif|\
                 nuus|novidades|nyhetsbrev|rundbrief|newsletter|in this issue|in this edition|\
                 this week's|this week in|issue #|issue no|edition|weekly digest|daily digest|digest|\
                 roundup|round-up|top stories|must reads|read more|read the full|read in app|\
                 read online|keep reading|continue reading|view in browser|\
                 view this email in your browser|view online|open in browser|forwarded this|\
                 was forwarded to you|new post|new episode|listen now|listen on|in today's|\
                 from the archive|editor's|what we're reading|im browser ansehen|im browser anzeigen|\
                 im browser öffnen|ausgabe|weiterlesen|diese woche|version en ligne|\
                 voir dans le navigateur|lire la suite|lire l'article|cette semaine|\
                 ver en el navegador|leer más|esta semana|boletín|ver no navegador|leia mais|\
                 ler mais|bekijk in browser|bekijk online|lees verder|lees meer|deze week|\
                 nieuwsbrief|nuusbrief|lees meer|hierdie week|leggi di più|メルマガ|ニュースレター|今週の|ブラウザで|\
                 続きを読む"
            }
            Self::Invitation => {
                "meetup|next meetup|rsvp|register here|sign up here|get your tickets|early-bird|\
                 webinar|register now|save your seat|save your spot|reserve your spot|\
                 reserve your seat|join us for|join us on|tickets on sale|line-up|lineup|live demo|\
                 free workshop|open house|early bird|jetzt anmelden|inscrivez-vous|regístrate|\
                 inscreva-se|meld je aan|schrijf je in|参加登録"
            }
            Self::Subscription => {
                "unsubscribe|opt out of|manage preferences|manage your preferences|email preferences|\
                 update your preferences|manage your subscription|you're receiving this|\
                 you are receiving this|you received this email because|because you subscribed|\
                 because you signed up|because you opted in|no longer wish to receive|stop receiving|\
                 subscribe|our mailing list|abmelden|abbestellen|newsletter abmelden|se désabonner|\
                 se désinscrire|désinscription|darse de baja|cancelar suscripción|\
                 cancelar a inscrição|cancelar inscrição|descadastrar|uitschrijven|afmelden|\
                 teken uit|annulla iscrizione|配信停止|配信解除|購読"
            }
            Self::Opinion => {
                "how did we do|rate your|leave a review|write a review|share your feedback|\
                 tell us what you think|take our survey|short survey|quick survey|how was your|\
                 bewerten sie|umfrage|donnez votre avis|valora tu|avalie|beoordeel|アンケート"
            }
            Self::Question => {
                "can you|could you|would you|will you|are you free|are you around|are you able|\
                 do you have|do you want|do you know|what do you think|let me know|when suits|\
                 does that work|does this work|shall we|should we|any chance|would it be|is it ok if|\
                 are we still|kannst du|könntest du|können sie|könnten sie|hast du|passt dir|\
                 sag bescheid|peux-tu|pourrais-tu|pouvez-vous|pourriez-vous|es-tu|dis-moi|puedes|\
                 podrías|¿te viene|¿podemos|avísame|dime si|você pode|pode me|podes|me avisa|diz-me|\
                 kun je|zou je|kan jy|sal jy|laat weet|laat me weten|puoi|fammi sapere|いかがでしょう|教えて|\
                 ungakwazi|ngicela"
            }
            Self::Familiar => {
                "i'm |i've |i'll |i'd |i was |i am |i have |i think |i just |i can |i had |i saw |\
                 i wanted |we're |see you|speak soon|talk soon|catch up|hope you're|hope you are|\
                 hope all|good to see you|great to see you|lovely to|thanks again|thanks so much|\
                 thanks for your|cheers|take care|best wishes|kind regards|sorry for|sorry i|haha|\
                 no rush|my mum|my dad|my wife|my husband|the kids|attached is|i've attached|\
                 ich habe|ich bin|ich kann|liebe grüße|viele grüße|bis bald|lg |mfg|je suis|j'ai |\
                 je peux|je vous|bisous|bises|à bientôt|bien à vous|bonne journée|estoy|tengo|\
                 he visto|un abrazo|un saludo|besos|nos vemos|estou|tenho|um abraço|beijos|abraços|\
                 ik ben|ik heb|ik kan|groetjes|groeten|tot snel|ek het|ek is|ek kan|baie dankie|\
                 groete|sien jou|sono |un abbraccio|ciao|お疲れ様|よろしくお願い|ngiyabonga|sawubona"
            }
            Self::FirstPerson => {
                "i|i'm|i’m|i've|i’ve|i'll|i’ll|i'd|i’d|i was|i have|i can|i think|i don't|i don’t|\
                 i just|i know|ich|ich habe|ich bin|ich kann|mir|mich|je|j'ai|j’ai|je suis|je vais|\
                 moi|yo|estoy|he|tengo|puedo|quería|eu|estou|tenho|posso|queria|ik|ik ben|ik heb|\
                 ik kan|mij|io|ho|sono|vorrei|jag|jag har|ek|ek het|ek is|私|僕|ngiya|ngizo"
            }
            Self::Relayed => {
                "above this line|reply above|sent you a message|sent you a new message|\
                 sent a message|you have a new message|new message from|message from|a note from|\
                 left you a message|left you a note|wrote to you|has replied|replied to your|\
                 responded to your|has responded|answered your|commented|wrote:|added a comment|\
                 hat dir geschrieben|hat ihnen geschrieben|hat geantwortet|neue nachricht von|\
                 nachricht von|vous a écrit|a répondu|message de|te ha escrito|ha respondido|\
                 mensaje de|enviou uma mensagem|respondeu|mensagem de|heeft je een bericht|\
                 heeft gereageerd|bericht van|ti ha scritto|ha risposto|messaggio da|さんから|boodskap van"
            }
            Self::Crowd => {
                "dear all|hi all|hello all|hi everyone|hello everyone|hey everyone|dear everyone|\
                 dear neighbours|dear neighbour|dear neighbors|dear residents|dear resident|\
                 dear parents|dear parents and carers|dear parent|dear families|dear members|\
                 dear member|dear colleagues|dear tenants|dear tenant|dear customer|dear customers|\
                 dear friends|hi team|hi folks|hello folks|hey folks|hi both|to all residents|\
                 hallo zusammen|liebe eltern|liebe nachbarn|liebe mitglieder|liebe kolleg|\
                 liebe alle|sehr geehrte damen und herren|chers parents|chers voisins|\
                 chers adhérents|bonjour à tous|bonjour à toutes|chers collègues|hola a todos|\
                 estimadas familias|estimados vecinos|queridos|olá a todos|caros|\
                 prezados|beste allemaal|hallo allemaal|beste ouders|beste bewoners|beste leden|\
                 beste buren|ciao a tutti|cari genitori|gentili|hej alla|liewe ouers|beste almal|\
                 sanibonani"
            }
            Self::Deadline => {
                "due date|payment due|due on|due by|is due|are due|overdue|past due|\
                 final reminder|last reminder|final notice|deadline|closing date|expires on|\
                 expires in|expires soon|will expire|is expiring|about to expire|no later than|\
                 at the latest|outstanding balance|outstanding amount|amount due|days left|\
                 renewal date|fällig|überfällig|zahlungserinnerung|mahnung|spätestens|läuft ab|\
                 frist|à payer avant|date limite|au plus tard|échéance|arrive à expiration|\
                 impayé|fecha límite|vencimiento|vence el|a más tardar|caduca|vencido|\
                 data limite|vencimento|vence em|o mais tardar|expira em|vervaldatum|uiterlijk|\
                 verloopt|betalingsherinnering|betaal voor|betaaldatum|verval op|scadenza|\
                 scade il|entro il|förfallodag|senast den|betalningspåminnelse|支払期限|期限|締切|\
                 お支払いください|截止"
            }
            Self::Demand => {
                "action required|action needed|action is required|you need to|you must|\
                 you'll need to|you will need to|please complete|please confirm|please sign|\
                 please provide|please send|please submit|please update|please pay|please fill|\
                 please reply|please respond|please return|please advise|please review|\
                 please check|kindly|awaiting approval|awaiting your|waiting for you|\
                 waiting for your|requires your|needs your|need you to|to avoid|\
                 review and sign|respond by|reply by|pay now|finish setting up|complete your|\
                 handlung erforderlich|bitte bestätigen|bitte überweisen|bitte senden|\
                 bitte unterschreiben|bitte ausfüllen|sie müssen|du musst|action requise|\
                 veuillez|merci de|vous devez|acción requerida|por favor confirma|\
                 por favor confirme|por favor envía|por favor envíe|debes|debe |\
                 ação necessária|por favor envie|você precisa|deve |actie vereist|gelieve|\
                 je moet|u moet|wil je|vul het|jy moet|u moet asseblief|bevestig asseblief|\
                 azione richiesta|ti preghiamo di|si prega di|devi |åtgärd krävs|du måste|\
                 vänligen|してください|必要があります|请确认|请在"
            }
            Self::Settled => {
                "no action required|no action needed|no action is|nothing you need to do|\
                 nothing to do|don't need to do|do not need to do|no further action|\
                 you don't have to|charged automatically|will be charged|automatic payment|\
                 automatically renew|direct debit|paid in full|has been completed|\
                 thank you for your payment|kein handlungsbedarf|sie müssen nichts|\
                 automatisch abgebucht|lastschrift|aucune action|vous n'avez rien à faire|\
                 prélevé automatiquement|prélèvement automatique|no tienes que hacer nada|\
                 no es necesario|domiciliación|cargo automático|não precisa de fazer nada|\
                 não é necessário|débito automático|débito direto|je hoeft niets|u hoeft niets|\
                 automatische incasso|automatisch afgeschreven|jy hoef niks|debietorder|\
                 debit order|non devi fare nulla|addebito automatico|du behöver inte|autogiro|\
                 手続きは不要|自動的に"
            }
            Self::Paper => {
                "contract|agreement|lease|tenancy|certificate|policy document|insurance policy|\
                 signed copy|payslip|tax invoice|offer letter|licence key|license key|warranty|\
                 transcript|permit|visa|passport|quotation|proposal|completed document|vertrag|\
                 mietvertrag|bescheinigung|zertifikat|gehaltsabrechnung|police|garantie|\
                 contrat|bail|attestation|certificat|bulletin de paie|devis|contrato|\
                 certificado|nómina|póliza|presupuesto|garantía|apólice|recibo de vencimento|\
                 garantia|orçamento|huurcontract|loonstrook|polis|offerte|certificaat|kontrak|\
                 huurkontrak|betaalstrokie|sertifikaat|contratto|certificato|busta paga|\
                 polizza|garanzia|preventivo|avtal|intyg|lönebesked|契約|証明書|保証|给与|合同"
            }
            Self::Attached => {
                "attached|attachment|enclosed|please find|herewith|im anhang|anbei|beigefügt|\
                 ci-joint|en pièce jointe|pièce jointe|adjunto|adjunta|en anexo|em anexo|anexo|\
                 segue em|bijgevoegd|bijlage|in de bijlage|aangeheg|aanhangsel|in allegato|\
                 allegato|bifogad|bifogat|bilaga|添付|附件"
            }
        }
    }
}

struct Phrases {
    matcher: AhoCorasick,
    cues: Vec<Cue>,
    compound: Vec<bool>,
}

const COMPOUND_MARK: char = '~';

const SUBJECT_WORDS: &[(Cue, &str)] = &[
    (
        Cue::Order,
        "order|delivery|parcel|package|shipment|shipped|dispatched|delivered|~bestellung|\
         ~lieferung|~sendung|paket|commande|livraison|colis|pedido|entrega|envío|encomenda|\
         ~bestelling|~levering|pakket|aflewering|ordine|spedizione|consegna|beställning|\
         leverans",
    ),
    (
        Cue::Money,
        "payment|bill|refund|statement|charge|charged|paid|invoices|~rechnung|~abrechnung|\
         ~zahlung|facture|relevé|échéance|extracto|cobro|extrato|cobrança|conta|rekening|\
         ~rekening|~factuur|~nota|bolletta|estratto conto|~räkning|kvitto|請求|明細|領収書",
    ),
    (
        Cue::Booking,
        "booking|reservation|appointment|flight|check-in|~buchung|~reservierung|termin|\
         ~termin|réservation|vol|reserva|vuelo|voo|reservering|~afspraak|vlucht|bespreking|\
         volo|bokning|予約",
    ),
    (
        Cue::Account,
        "account|subscription|membership|terms|abonnement|suscripción|assinatura|abbonamento|\
         prenumeration|~vertrag|規約",
    ),
    (
        Cue::CaseRecord,
        "application|registration|results|ticket|case|enquiry|claim|bewerbung|anmeldung|\
         antrag|candidature|dossier|inscription|solicitud|inscripción|candidatura|aanvraag|\
         inschrijving|aansoek|ansökan|申請",
    ),
];

fn build(entries: impl Iterator<Item = (Cue, &'static str)>) -> Phrases {
    let mut phrases = Vec::new();
    let mut cues = Vec::new();
    let mut compound = Vec::new();
    for (cue, phrase) in entries {
        compound.push(phrase.starts_with(COMPOUND_MARK));
        phrases.push(phrase.trim_start_matches(COMPOUND_MARK));
        cues.push(cue);
    }
    let matcher = AhoCorasick::builder()
        .match_kind(MatchKind::Standard)
        .build(phrases)
        .expect("invariant: cue phrases are short literals");
    Phrases {
        matcher,
        cues,
        compound,
    }
}

static PHRASES: LazyLock<Phrases> = LazyLock::new(|| {
    build(
        Cue::ALL
            .into_iter()
            .flat_map(|cue| cue.phrases().split('|').map(move |phrase| (cue, phrase))),
    )
});

static SUBJECTS: LazyLock<Phrases> = LazyLock::new(|| {
    build(
        Cue::ALL
            .into_iter()
            .flat_map(|cue| cue.phrases().split('|').map(move |phrase| (cue, phrase)))
            .chain(
                SUBJECT_WORDS
                    .iter()
                    .flat_map(|(cue, words)| words.split('|').map(move |word| (*cue, word))),
            ),
    )
});

static PERCENT_OFF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[0-9]{1,2}\s?%").expect("invariant: valid percent pattern"));

static NUMBERED_ISSUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:issue|edition|volume|vol|ausgabe|numéro|número)\.? ?(?:no\.? ?)?[0-9]{1,4}\b")
        .expect("invariant: valid issue pattern")
});

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CueCounts([u8; Cue::ALL.len()]);

impl CueCounts {
    pub(crate) const NONE: Self = Self([0; Cue::ALL.len()]);

    pub(crate) fn of(&self, cue: Cue) -> u8 {
        self.0[cue as usize]
    }

    pub(crate) fn has(&self, cue: Cue) -> bool {
        self.of(cue) > 0
    }
}

fn starts_word(text: &str, at: usize) -> bool {
    !text[..at]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric() && (c as u32) < 0x2e80)
}

fn ends_word(text: &str, at: usize) -> bool {
    !text[..at].ends_with(|c: char| c.is_alphanumeric() && (c as u32) < 0x2e80)
        || !text[at..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() && (c as u32) < 0x2e80)
}

pub(crate) fn count_split(lower: &str, split_at: usize) -> (CueCounts, CueCounts) {
    let Phrases {
        matcher,
        cues,
        compound,
    } = &*PHRASES;
    let mut seen_open = [0u64; 24];
    let mut seen_whole = [0u64; 24];
    let mut open = CueCounts::default();
    let mut whole = CueCounts::default();
    for found in matcher.find_overlapping_iter(lower) {
        let index = found.pattern().as_usize();
        let word = index >> 6;
        let bit = 1u64 << (index & 63);
        let in_open = found.end() <= split_at;
        let already_whole = word < seen_whole.len() && (seen_whole[word] & bit) != 0;
        let already_open = !in_open || (word < seen_open.len() && (seen_open[word] & bit) != 0);
        if already_whole && already_open {
            continue;
        }
        if !(compound[index] || starts_word(lower, found.start())) || !ends_word(lower, found.end())
        {
            continue;
        }
        if !already_whole {
            if word < seen_whole.len() {
                seen_whole[word] |= bit;
            }
            let slot = &mut whole.0[cues[index] as usize];
            *slot = slot.saturating_add(1);
        }
        if in_open && !already_open {
            if word < seen_open.len() {
                seen_open[word] |= bit;
            }
            let slot = &mut open.0[cues[index] as usize];
            *slot = slot.saturating_add(1);
        }
    }
    if open.has(Cue::Offer) && PERCENT_OFF.is_match(&lower[..split_at]) {
        let slot = &mut open.0[Cue::Offer as usize];
        *slot = slot.saturating_add(1);
    }
    if whole.has(Cue::Offer) && PERCENT_OFF.is_match(lower) {
        let slot = &mut whole.0[Cue::Offer as usize];
        *slot = slot.saturating_add(1);
    }
    (open, whole)
}

pub(crate) fn count_subject(lower: &str) -> CueCounts {
    let mut counts = tally(&SUBJECTS, lower);
    if NUMBERED_ISSUE.is_match(lower) {
        let slot = &mut counts.0[Cue::Issue as usize];
        *slot = slot.saturating_add(1);
    }
    counts
}

fn tally(phrases: &Phrases, lower: &str) -> CueCounts {
    let Phrases {
        matcher,
        cues,
        compound,
    } = phrases;
    let mut seen = [0u64; 24];
    let mut counts = CueCounts::default();
    for found in matcher.find_overlapping_iter(lower) {
        let index = found.pattern().as_usize();
        let word = index >> 6;
        let bit = 1u64 << (index & 63);
        if (word < seen.len() && (seen[word] & bit) != 0)
            || !(compound[index] || starts_word(lower, found.start()))
            || !ends_word(lower, found.end())
        {
            continue;
        }
        if word < seen.len() {
            seen[word] |= bit;
        }
        let slot = &mut counts.0[cues[index] as usize];
        *slot = slot.saturating_add(1);
    }
    if counts.has(Cue::Offer) && PERCENT_OFF.is_match(lower) {
        let slot = &mut counts.0[Cue::Offer as usize];
        *slot = slot.saturating_add(1);
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(lower: &str) -> CueCounts {
        count_split(lower, lower.len()).0
    }

    #[test]
    fn cues_match_whole_words_once_each_in_several_languages() {
        let counts = count("your order has shipped. your order number is 5. rechnung anbei");
        assert_eq!(counts.of(Cue::Order), 3);
        assert_eq!(counts.of(Cue::Money), 1);
        assert_eq!(count("private variation").of(Cue::Money), 0);
        assert_eq!(count("ご注文ありがとうございます").of(Cue::Order), 1);
        assert_eq!(count("").of(Cue::Offer), 0);
    }

    #[test]
    fn a_numbered_subject_is_an_issue_of_a_newsletter() {
        assert_eq!(count_subject("issue 42").of(Cue::Issue), 1);
        assert_eq!(count_subject("the pottery post, vol. 3").of(Cue::Issue), 1);
        assert_eq!(count_subject("an issue with order 42").of(Cue::Issue), 0);
    }

    #[test]
    fn a_percentage_counts_only_beside_an_offer() {
        assert_eq!(count("cpu is at 90%").of(Cue::Offer), 0);
        assert_eq!(count("shop now and take 20%").of(Cue::Offer), 2);
    }
}
