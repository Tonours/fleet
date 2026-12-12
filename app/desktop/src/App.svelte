<script lang="ts">
  import { tick } from 'svelte';
  import logo from '../src-tauri/icons/icon.png';
  import { invoke } from '@tauri-apps/api/core';
  import { dateLabel, failureOf, failures, present, type Failure, type Snapshot, type Target } from './board';

  let target = $state<Target>('local');
  let board = $state.raw<Snapshot | null>(null);
  let error = $state<Failure | null>(null);
  let loading = $state(false);
  let retry = $state(0);
  let feed: HTMLElement;
  const reviews = $derived(board?.prs?.requests?.length);
  const view = $derived(board && present(board));
  const stale = $derived(board?.sources.filter(source => source.stale).map(s => s.name) ?? []);

  $effect(() => {
    const source = target;
    void retry;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    let delay = 5000;
    let lastFailure: 'busy' | 'connection' | null = null;

    async function refresh() {
      loading = true;
      try {
        const next = await invoke<Snapshot>('snapshot', { target: source });
        if (!active) return;
        // Keep the first visible subject in place when new notes reorder the board.
        const top = feed.getBoundingClientRect().top;
        const anchor = feed.scrollTop > 0
          ? Array.from(feed.querySelectorAll(':scope > *')).find(el => el.getBoundingClientRect().bottom > top)
          : undefined;
        const offset = anchor?.getBoundingClientRect().top;
        // A successful retry removes its button. Keep keyboard focus in the view.
        if (feed.querySelector('button:focus')) feed.focus({ preventScroll: true });
        board = next;
        error = null;
        delay = 5000;
        lastFailure = null;
        await tick();
        if (active && anchor?.isConnected && offset !== undefined) {
          feed.scrollTop += anchor.getBoundingClientRect().top - offset;
        }
      } catch (reason) {
        if (!active) return;
        error = failureOf(reason);
        if (error === 'refused' || error === 'incompatible') {
          board = null;
          return;
        }
        const kind = error === 'unavailable' ? 'busy' : 'connection';
        const initial = kind === 'busy' ? 1000 : 10000;
        delay = kind === lastFailure ? Math.min(delay * 2, 30000) : initial;
        lastFailure = kind;
      } finally {
        if (active) loading = false;
      }
      if (active) timer = setTimeout(refresh, delay);
    }

    void refresh();
    return () => { active = false; clearTimeout(timer); };
  });

  function retryNow() {
    if (!loading) retry++;
  }

  function changeSource(event: Event & { currentTarget: HTMLSelectElement }) {
    board = null;
    error = null;
    feed.scrollTop = 0;
    target = event.currentTarget.value as Target;
  }
</script>

<header>
  <div class="brand"><img src={logo} alt="" width="22" height="22" /> Fleet</div>
  <div class="connection">
    <select aria-label="Source Fleet" value={target} onchange={changeSource}>
      <option value="local">Ce poste</option>
      <option value="macbook-work">macbook-work</option>
    </select>
    <button aria-label="Actualiser" title="Actualiser" aria-disabled={loading} onclick={retryNow}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M20 5v6h-6M20 11a8 8 0 1 0-1.6 6" />
      </svg>
    </button>
  </div>
</header>
<div class="status">
  <span role="status" class:warning={!!error || board?.paused}>
    {error ? failures[error] : board?.paused ? 'Fleet en pause' : board ? 'Lecture seule' : 'Connexion…'}
  </span>
  {#if board}
    <time datetime={board.at}>{error ? 'Dernière lecture' : 'Relevé du'} {dateLabel(board.at)}</time>
  {/if}
</div>

<!-- svelte-ignore a11y_no_noninteractive_tabindex (Scrollable snapshot must support keyboard navigation in WebKit.) -->
<main bind:this={feed} tabindex="0" aria-label="Activité Fleet">
  {#if board && view}
    {#if stale.length}
      <p class="warning">Données à actualiser · {stale.join(', ')}</p>
    {/if}
    {#if view.priority}
      <section class="priority">
        <p><i></i>À examiner · {view.priority.label}</p>
        <h1>{view.priority.text}</h1>
        {#if view.attention > 1}<p>{view.attention - 1} autre{view.attention > 2 ? 's' : ''} en attente</p>{/if}
      </section>
    {:else}
      <h1>{stale.length || error ? 'Dernier état connu' : 'Aucune décision en attente'}</h1>
    {/if}

    <dl>
      <div><dt>Mes PR</dt><dd>{board.prs?.total ?? 'Indisponible'}</dd></div>
      <div>
        <dt>Reviews demandées</dt>
        <dd>
          {#if reviews === undefined}
            Indisponible
          {:else if reviews >= 50}
            {reviews}+ <span>· liste limitée aux 50 plus anciennes</span>
          {:else}
            {reviews} <span>parmi les 50 plus anciennes</span>
          {/if}
        </dd>
      </div>
    </dl>
    {#if board.prs && board.prs.read < board.prs.total}
      <p>{board.prs.read} PR lues sur {board.prs.total}.</p>
    {/if}

    <h2>Dernières nouvelles</h2>
    {#each view.threads as thread (thread.id)}
      <article>
        <div class="subject">
          <h3>{thread.project} <span>/</span> {thread.slug}</h3>
          <time datetime={thread.date}>{dateLabel(thread.date, board.at)}</time>
        </div>
        <p>{thread.state}{thread.note ? ' · ' + thread.note : ''}</p>
      </article>
    {:else}
      <p>Aucune activité dans ce relevé.</p>
    {/each}
    {#if board.threads.more}<p>{board.threads.more} autres sujets hors du relevé.</p>{/if}
  {:else if error}
    <section class="empty">
      <h1>{target === 'local' ? 'Ce poste' : 'macbook-work'}</h1>
      <p>
        {#if error === 'refused'}
          Fleet n’autorise pas cette lecture. Vérifie les droits du client.
        {:else if error === 'incompatible'}
          Le daemon doit prendre en charge le protocole 1 et la lecture du tableau.
        {:else if error === 'unavailable'}
          Fleet répond mais le relevé n’est pas disponible. Nouvelle tentative automatique.
        {:else if error === 'tooLarge'}
          La réponse dépasse la limite de 16 Mio. Consulte le tableau avec le CLI Fleet.
        {:else if error === 'invalid'}
          Le relevé reçu est incomplet ou illisible. Vérifie la version du daemon.
        {:else if target === 'local'}
          Vérifie que le daemon Fleet est lancé sur ce poste ou choisis le Mac dans le menu.
        {:else}
          Vérifie la connexion SSH à macbook-work et le daemon sur le Mac.
        {/if}
      </p>
      <button aria-disabled={loading} onclick={retryNow}>Réessayer</button>
    </section>
  {/if}
</main>
