(() => {
  const $ = (s, root = document) => root.querySelector(s);
  const $$ = (s, root = document) => [...root.querySelectorAll(s)];
  const esc = (v = '') => String(v).replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
  const state = { projects: [], assets: [], sources: [], activeProject: '', activeView: 'overview', localMediaRootId: '', localMediaPath: '', selectedSourcePath: '' };
  const views = ['overview','projects','assets','editor','review'];

  async function api(path, options = {}) {
    const response = await fetch(path, { headers: { 'Content-Type':'application/json', ...(options.headers || {}) }, ...options });
    const data = response.status === 204 ? null : await response.json().catch(() => null);
    if (!response.ok) throw new Error(data?.error || `Request failed (${response.status})`);
    return data;
  }
  function toast(message, kind = 'success') {
    const node = document.createElement('div'); node.className = `toast ${kind}`; node.textContent = message;
    $('#toast-region').append(node); setTimeout(() => node.remove(), 3600);
  }
  function setView(name) {
    if (!views.includes(name)) return;
    state.activeView = name;
    $$('.view').forEach(v => v.classList.toggle('active-view', v.id === `view-${name}`));
    $$('.nav-item').forEach(a => a.classList.toggle('active', a.dataset.view === name));
    const label = ({overview:'Overview',projects:'Projects',assets:'Asset library',editor:'Short builder',review:'Review & export'})[name];
    $('#crumb-current').textContent = label;
    if (name === 'assets') renderAssets();
    if (name === 'editor') prepareEditor();
    if (name === 'review') prepareReview();
    window.location.hash = name;
  }
  function modal(open) { $('#project-modal').hidden = !open; if (open) setTimeout(() => $('#project-title').focus(), 30); }
  function projectCard(p) {
    const progress = p.status === 'rendering' ? 'RENDERING' : p.approval_status === 'approved' ? 'APPROVED' : p.render_path ? 'REVIEW' : p.timeline ? 'EDITING' : 'DRAFT';
    const date = new Date(Number(p.updated_at) * 1000).toLocaleDateString(undefined, { month:'short', day:'numeric' });
    return `<article class="project-card glass" data-project-card="${esc(p.id)}" tabindex="0" role="button" aria-label="Open project ${esc(p.title)}"><div class="project-art"><span class="project-status">${progress}</span><span class="art-label">POV STORY · ${p.target_duration}s</span></div><h3 class="project-title">${esc(p.title)}</h3><p class="project-subtitle">${esc(p.channel_profile.replaceAll('_',' '))} · ${p.target_duration}s vertical</p><div class="project-card-bottom"><span>UPDATED ${date.toUpperCase()}</span><span class="project-open">Open project ↗</span></div></article>`;
  }
  function renderProjects() {
    $('#stat-projects').textContent = state.projects.length;
    $('#project-count').textContent = state.projects.length;
    $('#heading-project-count').textContent = state.projects.length;
    $('#project-grid').innerHTML = state.projects.length ? state.projects.slice(0,3).map(projectCard).join('') : $('#project-grid').dataset.empty || $('#project-grid').innerHTML;
    if (!state.projects.length && !$('#project-grid .empty-card')) {
      $('#project-grid').innerHTML = `<div class="empty-card glass"><div class="empty-orbit"><span>✳</span></div><h3>Your next story starts here.</h3><p>Create a project to bring your footage, hook and captions into one focused workspace.</p><button class="create-button" id="empty-create">＋ Create a project</button></div>`;
    }
    $('#all-projects').innerHTML = state.projects.length ? state.projects.map(projectCard).join('') : `<div class="empty-card glass"><div class="empty-orbit"><span>✳</span></div><h3>No projects yet.</h3><p>Start a new project to begin building your first Short.</p><button class="create-button" data-create>＋ New project</button></div>`;
    for (const select of ['#asset-project','#editor-project','#review-project']) {
      const el = $(select), previous = el.value || state.activeProject;
      const options = select === '#review-project' ? state.projects.filter(p => p.render_path).map(p => `<option value="${esc(p.id)}">${esc(p.title)}</option>`).join('') : state.projects.map(p => `<option value="${esc(p.id)}">${esc(p.title)}</option>`).join('');
      el.innerHTML = `<option value="">Choose a project</option>${options}`;
      if ([...el.options].some(o => o.value === previous)) el.value = previous;
    }
    $$('.project-card').forEach(card => {
      const open = () => { state.activeProject = card.dataset.projectCard; const p = state.projects.find(x => x.id === state.activeProject); $('#editor-project').value = p?.id || ''; $('#asset-project').value = p?.id || ''; setView('editor'); };
      card.addEventListener('click', open); card.addEventListener('keydown', e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); open(); } });
    });
  }
  async function refresh() {
    state.projects = await api('/api/projects');
    renderProjects();
    const [groups,summary]=await Promise.all([
      Promise.all(state.projects.map(project=>api(`/api/projects/${project.id}/assets`).catch(()=>[]))),
      api('/api/workspace')
    ]);
    const allAssets=groups.flat();
    $('#stat-assets').innerHTML=`${allAssets.length}<span class="stat-total"> assets</span>`;
    const unresolved=allAssets.filter(asset=>asset.review_status!=='approved').length;
    $('#rights-summary').textContent=unresolved?`${unresolved} need review`:allAssets.length?'Rights reviewed':'No assets yet';
    $('#stat-storage').textContent=formatBytes(summary.disk_usage_bytes);
    renderRecentJobs(summary.recent_jobs);
  }
  function formatBytes(bytes){if(!bytes)return '0 B';const units=['B','KB','MB','GB','TB'];const power=Math.min(Math.floor(Math.log(bytes)/Math.log(1024)),units.length-1);return `${(bytes/1024**power).toFixed(power?1:0)} ${units[power]}`;}
  function renderRecentJobs(jobs){
    if(!jobs.length){$('#latest-jobs').innerHTML='<div class="timeline-empty">Render jobs will appear here when you create a Short.</div>';return;}
    $('#latest-jobs').innerHTML=jobs.map(job=>{const stateClass=job.status==='completed'?'done':job.status==='failed'?'failed':['queued','validating','rendering'].includes(job.status)?'running':'';const time=new Date(Number(job.started_at)*1000).toLocaleString(undefined,{month:'short',day:'numeric',hour:'2-digit',minute:'2-digit'});return `<div class="job-row"><span class="job-title">${esc(job.title)}</span><span class="job-state ${stateClass}"><i></i>${esc(job.status)}${job.approval_status==='approved'?' · approved':''}</span><span class="job-time">${time}</span><span class="job-profile">1080 × 1920</span>${job.error?`<span class="job-error">${esc(job.error)}</span>`:''}</div>`;}).join('');
  }
  function selectedProject() { return $('#asset-project').value || $('#editor-project').value || $('#review-project').value || state.activeProject; }
  async function createProject(ev) {
    ev.preventDefault();
    try {
      const p = await api('/api/projects', { method:'POST', body:JSON.stringify({ title:$('#project-title').value.trim(), channel_profile:'pov_story', target_duration:Number($('#project-duration').value) }) });
      state.activeProject = p.id; modal(false); $('#project-form').reset(); await refresh(); setView('editor'); $('#editor-project').value = p.id; prepareEditor(); toast('Project created. Add your opening hook when you’re ready.');
    } catch (e) { toast(e.message,'error'); }
  }
  async function renderAssets() {
    const project = $('#asset-project').value || state.activeProject;
    if (!project) { $('#asset-list').innerHTML = `<div class="empty-card glass compact"><h3>Choose a project to view its assets.</h3><p>Only files placed in your YouCash inbox are scanned.</p></div>`; return; }
    $('#asset-project').value = project;
    try { state.assets = await api(`/api/projects/${project}/assets`); } catch(e) { toast(e.message,'error'); return; }
    $('#stat-assets').textContent = state.assets.length;
    const pending = state.assets.filter(a => a.review_status !== 'approved').length;
    $('#rights-summary').textContent = pending ? `${pending} need review` : state.assets.length ? 'Rights reviewed' : 'No assets yet';
    if (!state.assets.length) { $('#asset-list').innerHTML = `<div class="empty-card glass compact"><h3>No media found in your inbox.</h3><p>Place original or licensed media in <code>workspace/inbox/</code>, then scan again.</p></div>`; return; }
    $('#asset-list').innerHTML = state.assets.map(a => `<article class="asset-card panel glass" data-asset="${esc(a.id)}"><div class="asset-top"><div class="asset-info"><strong>${esc(a.file_name)}</strong><p>${a.duration.toFixed(1)} sec · ${a.width && a.height ? `${a.width} × ${a.height}` : 'audio'} · ${a.has_audio ? 'audio included' : 'no audio track'}</p></div><span class="rights-badge ${a.review_status==='approved'?'approved':''}">${esc(a.review_status.replaceAll('_',' '))}</span></div><div class="asset-media">${a.width&&a.height?`<video controls playsinline preload="metadata" src="/api/assets/${encodeURIComponent(a.id)}/preview" aria-label="Preview ${esc(a.file_name)}"></video>`:`<audio controls preload="none" src="/api/assets/${encodeURIComponent(a.id)}/preview" aria-label="Preview ${esc(a.file_name)}"></audio>`}</div><form class="rights-form" data-rights="${esc(a.id)}"><label>Source / licence<input name="source" value="${esc(a.source)}" placeholder="Creator-owned, licence URL…" required></label><label>Rights basis<select name="rights_basis">${['unresolved','original','licensed','written_permission','public_domain','review_commentary'].map(v=>`<option value="${v}" ${a.rights_basis===v?'selected':''}>${v.replaceAll('_',' ')}</option>`).join('')}</select></label><label>Review status<select name="review_status">${['unresolved','review_required','approved','rejected'].map(v=>`<option value="${v}" ${a.review_status===v?'selected':''}>${v.replaceAll('_',' ')}</option>`).join('')}</select></label><label>Allowed platforms<input name="allowed_platforms" value="${esc(a.allowed_platforms.join(', '))}" placeholder="youtube"></label><label class="wide">Permission evidence<input name="permission_evidence" value="${esc(a.permission_evidence)}" placeholder="Local evidence path or licence reference"></label><label class="wide">Permission expiry<input name="expiry_date" value="${esc(a.expiry_date||'')}" placeholder="YYYY-MM-DD (optional)"></label><label class="check-field"><input type="checkbox" name="commercial_use_allowed" ${a.commercial_use_allowed?'checked':''}> Commercial use allowed</label><label class="check-field"><input type="checkbox" name="attribution_required" ${a.attribution_required?'checked':''}> Attribution required</label><button type="submit" class="secondary-button small">Save rights</button></form></article>`).join('');
    $$('.rights-form').forEach(form => form.addEventListener('submit', saveRights));
  }
  async function scanAssets() {
    const id = $('#asset-project').value || state.activeProject;
    if (!id) { toast('Choose or create a project first.','error'); return; }
    try { state.assets = await api(`/api/projects/${id}/assets/scan`,{method:'POST',body:'{}'}); $('#asset-project').value=id; await renderAssets(); await refresh(); toast(`Inbox scan complete · ${state.assets.length} assets found.`); }
    catch(e) { toast(e.message,'error'); }
  }
  async function saveRights(ev) {
    ev.preventDefault(); const f=ev.currentTarget, d=new FormData(f);
    try { await api(`/api/assets/${f.dataset.rights}/rights`,{method:'PUT',body:JSON.stringify({source:d.get('source'),rights_basis:d.get('rights_basis'),allowed_platforms:String(d.get('allowed_platforms')).split(',').map(x=>x.trim()).filter(Boolean),commercial_use_allowed:d.has('commercial_use_allowed'),attribution_required:d.has('attribution_required'),permission_evidence:d.get('permission_evidence'),expiry_date:d.get('expiry_date')||null,review_status:d.get('review_status')})}); await renderAssets(); await refresh(); toast('Rights record saved.'); }
    catch(e){toast(e.message,'error');}
  }
  async function uploadLocal(input, endpoint, projectId) {
    const file=input.files?.[0]; if(!file)return;
    try { const response=await fetch(`${endpoint}?filename=${encodeURIComponent(file.name)}`,{method:'POST',headers:{'Content-Type':'application/octet-stream'},body:file});const result=await response.json();if(!response.ok)throw new Error(result?.error||`Upload failed (${response.status})`);return result; }
    finally { input.value=''; }
  }
  async function loadStyleReference(projectId) {
    const box=$('#style-report');if(!projectId){box.textContent='Choose a project and upload a reference video.';return;}
    const ref=await api(`/api/projects/${projectId}/style-reference`);if(!ref){box.innerHTML='<div>No reference analyzed for this project yet.</div>';return;}
    const r=ref.report;box.innerHTML=`<div class="style-report-head"><strong>${esc(ref.file_name)}</strong><video controls playsinline preload="metadata" src="/api/projects/${encodeURIComponent(projectId)}/style-reference/preview"></video></div><p>${r.duration_seconds.toFixed(1)} sec · ${esc(r.resolution)} · ${r.scene_changes.length} detected cuts · average shot ${r.average_shot_seconds.toFixed(1)} sec</p><p><strong>Scene changes:</strong> ${r.scene_changes.length?r.scene_changes.map(t=>`${t.toFixed(1)}s`).join(' · '):'No strong cuts detected'}</p>${r.caption_samples?.length?`<p><strong>Caption text samples (OCR):</strong><br>${r.caption_samples.map(x=>esc(x)).join('<br>')}</p>`:'<p>No caption text detected in sampled frames.</p>'}<p>${esc(r.analysis_note)}</p><button type="button" class="secondary-button small" id="apply-reference-rhythm">Use scene rhythm in sequence</button>`;
    $('#apply-reference-rhythm').addEventListener('click',()=>applyReferenceRhythm(r));
  }
  function applyReferenceRhythm(report){
    const project=state.projects.find(x=>x.id===($('#editor-project').value||state.activeProject));if(!project)return;
    const duration=project.target_duration,bounds=[0,...report.scene_changes.filter(t=>t>0&&t<report.duration_seconds),report.duration_seconds];
    let shots=bounds.slice(1).map((end,i)=>end-bounds[i]).filter(x=>x>0.2);if(shots.length>10){const stride=shots.length/10;shots=Array.from({length:10},(_,i)=>shots.slice(Math.floor(i*stride),Math.floor((i+1)*stride)).reduce((a,b)=>a+b,0));}
    const scale=duration/shots.reduce((a,b)=>a+b,0);let used=0;const rows=shots.map((s,i)=>{const part=i===shots.length-1?duration-used:Math.round(s*scale*10)/10;used+=part;return {asset_id:'',source_in:0,source_out:part};});renderSegments(rows);toast('Scene rhythm copied as editable clip slots. Choose your own approved footage for each slot.');
  }
  async function prepareEditor() {
    const pId=$('#editor-project').value||state.activeProject;
    if(pId && $('#editor-project').value!==pId) $('#editor-project').value=pId;
    const p=state.projects.find(x=>x.id===pId); if(!p) return;
    try { state.assets=await api(`/api/projects/${pId}/assets`); } catch { state.assets=[]; }
    $('#duration-select').value=String(p.target_duration);if(![...$('#duration-select').options].some(o=>o.value===String(p.target_duration)))$('#duration-select').add(new Option(`${p.target_duration} seconds`,String(p.target_duration))); $('#hook-text').value=p.timeline?.hook||''; renderSegments(p.timeline?.segments||[]); renderCaptions(p.timeline?.captions||[]); $('#hook-counter').textContent=`${$('#hook-text').value.length} / 100`;
    $('#caption-color').value=p.timeline?.style?.caption_color||'#ffffff';$('#caption-position').value=p.timeline?.style?.caption_position||'lower';$('#caption-size').value=p.timeline?.style?.caption_size||58;loadStyleReference(pId).catch(e=>toast(e.message,'error'));loadSources(pId).catch(e=>toast(e.message,'error'));updateSequenceTotal();
    const music=$('#music-asset'); music.innerHTML=`<option value="">No music track</option>${state.assets.filter(a=>a.width===0&&a.has_audio).map(a=>`<option value="${esc(a.id)}" ${p.timeline?.music_asset_id===a.id?'selected':''}>${esc(a.file_name)}${a.review_status==='approved'?'':' · rights pending'}</option>`).join('')}`;
  }
  async function loadSources(projectId){state.sources=await api(`/api/projects/${projectId}/sources`);renderSources(projectId);}
  function setupLocalMediaTools() {
    const panel = $('.source-analysis-panel');
    const pathRow = $('.source-register-row', panel);
    if (!panel || !pathRow || $('#local-media-tools')) return;
    pathRow.hidden = true;
    pathRow.style.display = 'none';
    pathRow.nextElementSibling.hidden = true;
    pathRow.nextElementSibling.style.display = 'none';
    pathRow.insertAdjacentHTML('afterend', `
      <div class="local-media-tools" id="local-media-tools">
        <section class="local-browser">
          <div class="section-title-row"><div><h4>Choose a video from a trusted folder</h4><p>Browse your inbox, Downloads, or folders allowed by YOUCASH_SOURCE_DIRS.</p></div></div>
          <label class="local-root-label" for="local-media-root">Folder</label>
          <select id="local-media-root" aria-label="Trusted source folder"></select>
          <div class="local-media-location"><button type="button" class="secondary-button small" id="local-media-parent" disabled>↑ Up</button><span id="local-media-current" aria-live="polite">Loading folders…</span></div>
          <div class="local-media-lists">
            <div><strong>Folders</strong><div id="local-media-folders" class="local-media-items"></div></div>
            <div><strong>Videos</strong><div id="local-media-videos" class="local-media-items"></div></div>
          </div>
          <p id="local-media-selection" class="field-hint" aria-live="polite">Choose a video to continue.</p>
          <button type="button" class="create-button small" id="register-selected-source" disabled>Register selected video →</button>
        </section>
        <section class="provider-settings">
          <div class="section-title-row"><div><h4>AI agent team</h4><p>Moment Scout finds clips, then Hook Writer drafts a POV hook. Both read transcript text only.</p></div></div>
          <p class="agent-team-note">Each role has its own instructions and may use a different provider, key, and model. Configure both roles separately or let Hook Writer reuse Moment Scout's provider.</p>
          <p id="provider-status" class="provider-status" role="status" aria-live="polite">Checking provider setup…</p>
          <form id="provider-settings-form">
            <label for="agent-id">Agent role</label>
            <select id="agent-id" name="agent_id">
              <option value="moment-scout">Moment Scout</option>
              <option value="hook-writer">Hook Writer</option>
            </select>
            <label for="ai-provider">Provider</label>
            <select id="ai-provider" name="provider">
              <option value="gemini">Google Gemini API (free-tier model)</option>
              <option value="groq">GroqCloud</option>
              <option value="openrouter">OpenRouter</option>
              <option value="openai">OpenAI</option>
              <option value="ollama">Ollama (local, no internet)</option>
            </select>
            <label for="provider-api-key"><span id="provider-key-label">Gemini</span> API key</label>
            <input id="provider-api-key" name="api_key" type="password" autocomplete="new-password" spellcheck="false" maxlength="512" placeholder="Paste your provider key here" required>
            <label for="provider-model">Model ID</label>
            <input id="provider-model" name="model" type="text" maxlength="128" value="gemini-4-hydrogen" required>
            <label for="provider-max-cost">Per-job estimated AI spend limit (USD)</label>
            <input id="provider-max-cost" name="max_cost_usd" type="number" min="0.01" step="0.01" value="1.00" required>
            <p class="field-hint">Connection check sends one small test request. The key stays in server memory until restart. This estimate is not a provider billing cap; confirm the selected model is on your free tier. Free-tier usage estimates can be set to zero with server environment variables, which disables this estimate guard. Free Gemini prompts may be used to improve Google's services, so do not send sensitive transcripts.</p>
            <button type="submit" class="secondary-button small" id="check-provider">Test provider &amp; save in memory</button>
          </form>
        </section>
      </div>`);

    $('#local-media-root').addEventListener('change', event => {
      state.localMediaRootId = event.target.value;
      state.localMediaPath = '';
      state.selectedSourcePath = '';
      loadLocalMediaFolder().catch(showLocalMediaError);
    });
    $('#local-media-tools').addEventListener('click', event => {
      const parent = event.target.closest('#local-media-parent');
      if (parent) {
        state.localMediaPath = state.localMediaPath.split('/').filter(Boolean).slice(0, -1).join('/');
        state.selectedSourcePath = '';
        loadLocalMediaFolder().catch(showLocalMediaError);
        return;
      }
      const folder = event.target.closest('[data-local-folder]');
      if (folder) {
        state.localMediaPath = folder.dataset.localFolder;
        state.selectedSourcePath = '';
        loadLocalMediaFolder().catch(showLocalMediaError);
        return;
      }
      const video = event.target.closest('[data-local-video]');
      if (video) {
        state.selectedSourcePath = video.dataset.localVideo;
        $('#local-media-selection').textContent = `Selected: ${video.dataset.localName}`;
        $('#register-selected-source').disabled = false;
        $$('.local-media-video').forEach(button => button.classList.toggle('selected', button === video));
        return;
      }
      if (event.target.closest('#register-selected-source')) registerSelectedSource();
    });
    $('#provider-settings-form').addEventListener('submit', checkOpenAiSettings);
    $('#ai-provider').addEventListener('change', updateProviderDefaults);
    $('#agent-id').addEventListener('change', () => loadProviderStatus().catch(showProviderStatusError));
    loadLocalMediaRoots().catch(showLocalMediaError);
    loadProviderStatus().catch(showProviderStatusError);
  }
  async function loadLocalMediaRoots() {
    const roots = await api('/api/local-media/roots');
    const select = $('#local-media-root');
    select.innerHTML = roots.map(root => `<option value="${esc(root.id)}">${esc(root.label)}</option>`).join('');
    if (!roots.length) {
      select.disabled = true;
      $('#local-media-current').textContent = 'No trusted folders are available.';
      $('#local-media-folders').textContent = '';
      $('#local-media-videos').textContent = '';
      return;
    }
    state.localMediaRootId = roots[0].id;
    select.value = state.localMediaRootId;
    await loadLocalMediaFolder();
  }
  async function loadLocalMediaFolder() {
    if (!state.localMediaRootId) return;
    const query = new URLSearchParams();
    if (state.localMediaPath) query.set('path', state.localMediaPath);
    const folder = await api(`/api/local-media/${encodeURIComponent(state.localMediaRootId)}?${query}`);
    const rootLabel = $('#local-media-root').selectedOptions[0]?.textContent || 'Trusted folder';
    const current = [rootLabel, ...folder.current_path.split('/').filter(Boolean)].join(' / ');
    $('#local-media-current').textContent = current;
    $('#local-media-parent').disabled = !folder.current_path;
    $('#local-media-folders').innerHTML = folder.directories.length
      ? folder.directories.map(item => `<button type="button" class="local-media-item" data-local-folder="${esc(item.path)}">📁 ${esc(item.name)}</button>`).join('')
      : '<span class="local-media-empty">No subfolders</span>';
    $('#local-media-videos').innerHTML = folder.videos.length
      ? folder.videos.map(item => `<button type="button" class="local-media-item local-media-video" data-local-video="${esc(item.path)}" data-local-name="${esc(item.name)}">${esc(item.name)}<small>${formatBytes(item.size_bytes)}</small></button>`).join('')
      : '<span class="local-media-empty">No supported videos here</span>';
    state.selectedSourcePath = '';
    $('#local-media-selection').textContent = 'Choose a video to continue.';
    $('#register-selected-source').disabled = true;
  }
  function showLocalMediaError(error) {
    $('#local-media-current').textContent = `Folder browser error: ${error.message}`;
    toast(`Could not browse local videos: ${error.message}`, 'error');
  }
  async function registerSelectedSource() {
    const projectId = $('#editor-project').value || state.activeProject;
    if (!projectId) { toast('Choose a project first.', 'error'); return; }
    if (!state.selectedSourcePath) { toast('Choose a video first.', 'error'); return; }
    const button = $('#register-selected-source');
    button.disabled = true;
    try {
      const source = await api(`/api/projects/${projectId}/sources`, {
        method: 'POST',
        body: JSON.stringify({ path: state.selectedSourcePath })
      });
      state.selectedSourcePath = '';
      await loadSources(projectId);
      $('#local-media-selection').textContent = 'Choose another video to continue.';
      toast(`Registered ${source.file_name}. Record its rights in Asset library before rendering.`);
    } catch (error) {
      toast(error.message, 'error');
    } finally {
      button.disabled = !state.selectedSourcePath;
    }
  }
  async function loadProviderStatus() {
    const agentId = $('#agent-id').value;
    const status = await api(`/api/providers/status?agent_id=${encodeURIComponent(agentId)}`);
    const limit = status.max_cost_usd == null ? '' : ` · $${Number(status.max_cost_usd).toFixed(2)} per job`;
    $('#provider-status').textContent = status.configured
      ? `Configured: ${providerLabel(status.provider)} · ${status.model || 'model not reported'}${limit}.`
      : 'Not configured. Choose a provider, paste its key, and test the connection.';
    $('#provider-status').classList.toggle('configured', status.configured);
    if (status.provider && [...$('#ai-provider').options].some(option => option.value === status.provider)) {
      $('#ai-provider').value = status.provider;
    }
    updateProviderDefaults(false);
    if (status.model) $('#provider-model').value = status.model;
    if (status.max_cost_usd != null) $('#provider-max-cost').value = Number(status.max_cost_usd).toFixed(2);
  }
  function showProviderStatusError(error) {
    $('#provider-status').textContent = `Could not read provider status: ${error.message}`;
    $('#provider-status').classList.add('error');
  }
  const providerDefaults = {
    gemini: { label: 'Gemini', model: 'gemini-4-hydrogen' },
    groq: { label: 'GroqCloud', model: 'openai/gpt-oss-20b' },
    openrouter: { label: 'OpenRouter', model: 'google/gemma-4-26b-a4b:free' },
    openai: { label: 'OpenAI', model: 'gpt-6.2-sol' },
    ollama: { label: 'Ollama (local)', model: 'qwen2.5:3b' }
  };
  function providerLabel(provider) { return providerDefaults[provider]?.label || 'Provider'; }
  function updateProviderDefaults(resetModel = true) {
    const provider = $('#ai-provider').value;
    const settings = providerDefaults[provider];
    if (!settings) return;
    const local = provider === 'ollama';
    $('#provider-key-label').textContent = local ? 'Local (no key needed)' : settings.label;
    if (resetModel) $('#provider-model').value = settings.model;
    const keyInput = $('#provider-api-key');
    keyInput.required = !local;
    keyInput.disabled = local;
    if (local) keyInput.value = '';
    keyInput.placeholder = local ? 'No API key needed for local Ollama' : `Paste your ${settings.label} API key here`;
  }
  async function checkOpenAiSettings(event) {
    event.preventDefault();
    const form = event.currentTarget;
    const data = new FormData(form);
    const button = $('#check-provider');
    const status = $('#provider-status');
    button.disabled = true;
    status.classList.remove('error', 'configured');
    const provider = String(data.get('provider'));
    status.textContent = `Testing ${providerLabel(provider)} connection…`;
    try {
      const result = await api('/api/providers/check', {
        method: 'POST',
        body: JSON.stringify({
          provider,
          agent_id: String(data.get('agent_id')),
          api_key: String(data.get('api_key') || ''),
          model: String(data.get('model')).trim(),
          max_cost_usd: Number(data.get('max_cost_usd'))
        })
      });
      $('#provider-api-key').value = '';
      if (provider === 'ollama') {
        status.textContent = `Connection passed. ${providerLabel(result.provider)} · ${result.model}; runs locally only during analysis and unloads after 2 minutes.`;
      } else {
        status.textContent = `Connection passed. ${providerLabel(result.provider)} · ${result.model}; estimated job limit $${Number(result.max_cost_usd).toFixed(2)}. Key held in server memory only.`;
      }
      status.classList.add('configured');
      toast(`${providerLabel(result.provider)} connection verified. Analyze / resume runs Moment Scout and Hook Writer.`);
    } catch (error) {
      status.textContent = `Connection check failed: ${error.message}`;
      status.classList.add('error');
    } finally {
      button.disabled = false;
    }
  }
  function renderSources(projectId){const box=$('#source-list');if(!state.sources.length){box.innerHTML='<div class="timeline-empty">No long source registered for this project.</div>';return;}box.innerHTML=state.sources.map(source=>`<article class="source-card" data-source="${esc(source.id)}"><div class="source-card-head"><div><strong>${esc(source.file_name)}</strong><p>${(source.duration_ms/1000/60).toFixed(1)} min · ${source.width} × ${source.height} · ${formatBytes(source.file_size)}</p></div><span class="rights-badge">${esc(source.analysis_state||'not analyzed').replaceAll('_',' ')}</span></div><div class="source-actions"><button type="button" class="secondary-button small" data-start-analysis="${esc(source.id)}">${source.analysis_state==='queued'||source.analysis_state==='running'?'Analysis running…':'Analyze / resume'}</button><span class="source-job-state" data-job-state>${esc(source.analysis_error||'')}</span></div><video class="source-preview" controls preload="none" src="/api/sources/${encodeURIComponent(source.id)}/preview" aria-label="Preview source ${esc(source.file_name)}"></video><div class="candidate-list" data-candidates></div></article>`).join('');box.querySelectorAll('[data-start-analysis]').forEach(button=>button.addEventListener('click',()=>startAnalysis(projectId,button.dataset.startAnalysis)));box.querySelectorAll('.source-card').forEach(card=>{const src=state.sources.find(x=>x.id===card.dataset.source);if(src?.analysis_state==='completed')loadCandidates(src.id).catch(e=>toast(e.message,'error'));else if((src?.analysis_state==='queued'||src?.analysis_state==='running')&&src.analysis_job_id)pollAnalysis(projectId,src.id,src.analysis_job_id);});}
  async function startAnalysis(projectId,sourceId){try{const job=await api(`/api/sources/${sourceId}/analyze`,{method:'POST',body:'{}'});pollAnalysis(projectId,sourceId,job.id);}catch(error){toast(error.message,'error');}}
  async function pollAnalysis(projectId,sourceId,jobId){const card=$(`[data-source="${CSS.escape(sourceId)}"]`);if(!card)return;try{const job=await api(`/api/analysis-jobs/${jobId}`);const status=card.querySelector('[data-job-state]');status.textContent=`${job.stage.replaceAll('_',' ')} · ${Math.round(job.progress*100)}%`;if(job.state==='completed'){await loadSources(projectId);await loadCandidates(sourceId);toast('Analysis complete. Review the candidate moments.');return;}if(job.state==='awaiting_provider'||job.state==='failed'){await loadSources(projectId);const refreshed=$(`[data-source="${CSS.escape(sourceId)}"]`);if(refreshed)refreshed.querySelector('[data-job-state]').textContent=job.error||job.state;return;}setTimeout(()=>pollAnalysis(projectId,sourceId,jobId),2500);}catch(error){toast(error.message,'error');}}
  async function loadCandidates(sourceId){const candidates=await api(`/api/sources/${sourceId}/candidates`);const card=$(`[data-source="${CSS.escape(sourceId)}"]`);if(!card)return;const box=card.querySelector('[data-candidates]');box.innerHTML=candidates.length?`<h4>Candidate moments (${candidates.length})</h4>${candidates.map((c,i)=>`<article class="candidate-card"><div><strong>${String(i+1).padStart(2,'0')} · ${formatClock(c.start_ms)}–${formatClock(c.end_ms)}</strong><span class="candidate-score">${Math.round(c.score*100)}%</span></div><p>${esc(c.why_watch)}</p><p class="candidate-hook">Hook idea: ${esc(c.hook)}</p>${c.context_needed?`<small>Context: ${esc(c.context_needed)}</small>`:''}<div><button type="button" class="secondary-button small" data-preview-time="${c.start_ms}">Preview moment</button> <button type="button" class="create-button small" data-use-candidate="${esc(c.id)}">Use this moment</button></div></article>`).join('')}`:'<div class="timeline-empty">No candidates yet. Run Analyze / resume.</div>';box.querySelectorAll('[data-preview-time]').forEach(button=>button.addEventListener('click',()=>{const video=card.querySelector('video');video.currentTime=Number(button.dataset.previewTime)/1000;video.play().catch(()=>{});}));box.querySelectorAll('[data-use-candidate]').forEach(button=>button.addEventListener('click',()=>useCandidate(button.dataset.useCandidate)));}
  function formatClock(ms){const total=Math.floor(Number(ms)/1000),h=Math.floor(total/3600),m=Math.floor(total%3600/60),s=total%60;return h?`${h}:${String(m).padStart(2,'0')}:${String(s).padStart(2,'0')}`:`${m}:${String(s).padStart(2,'0')}`;}
  async function useCandidate(candidateId){try{await api(`/api/candidates/${candidateId}/use`,{method:'POST',body:JSON.stringify({})});await refresh();setView('editor');await prepareEditor();toast('Candidate loaded into the editor. Check rights, captions, hook, and clip timing before rendering.');}catch(error){toast(error.message,'error');}}
  function continuationValues(values, usable) {
    const out=[]; let previous=null;
    for (const value of values) {
      const asset=usable.find(a=>a.id===value.asset_id);
      const originalIn=Number(value.source_in)||0;
      let sourceIn=originalIn;
      let sourceOut=Number(value.source_out);
      if(!Number.isFinite(sourceOut)||sourceOut<=sourceIn) sourceOut=Math.min(20,Number(asset?.duration)||20);
      if(previous&&value.asset_id&&previous.assetId===value.asset_id&&Math.abs(originalIn-previous.originalIn)<0.001){
        const length=Math.max(0.1,sourceOut-originalIn);
        sourceIn=previous.sourceOut;
        const maxOut=Number(asset?.duration)||Infinity;
        sourceOut=Math.min(sourceIn+length,maxOut>sourceIn?maxOut:sourceIn+length);
      }
      out.push({...value,source_in:sourceIn,source_out:sourceOut});
      previous=value.asset_id?{assetId:value.asset_id,originalIn,sourceOut}:null;
    }
    return out;
  }
  function applyContinuation(){
    const rows=$$('.segment-row',$('#segment-list'));if(!rows.length)return;
    const values=rows.map(row=>({asset_id:row.querySelector('.segment-asset').value,source_in:Number(row.querySelector('.segment-in').value),source_out:Number(row.querySelector('.segment-out').value)}));
    const fixed=continuationValues(values,state.assets);
    rows.forEach((row,i)=>{row.querySelector('.segment-in').value=fixed[i].source_in;row.querySelector('.segment-out').value=fixed[i].source_out;});
    updateSequenceTotal();
  }
  function bindSegmentRow(row){
    row.querySelectorAll('.segment-in,.segment-out').forEach(input=>input.addEventListener('input',updateSequenceTotal));
    row.querySelector('.segment-asset').addEventListener('change',()=>{const asset=state.assets.find(a=>a.id===row.querySelector('.segment-asset').value);if(asset){const out=row.querySelector('.segment-out');out.max=asset.duration;out.placeholder=`max ${asset.duration.toFixed(1)}s`;}applyContinuation();});
    row.querySelector('.remove-button').addEventListener('click',()=>{row.remove();renumberSegments();updateSequenceTotal();});
  }
  function renderSegments(existing=[]) {
    const box=$('#segment-list'); if(!state.assets.length){box.innerHTML='<div class="timeline-empty">Scan your inbox in Asset library to load project clips.</div>';return;}
    const usable=state.assets;
    const values=continuationValues(existing.length?existing:[{asset_id:'',source_in:0,source_out:Math.min(20,usable[0]?.duration||20)}],usable);
    box.innerHTML=values.map((v,i)=>`<div class="segment-row"><div class="segment-index"><b>${String(i+1).padStart(2,'0')}</b><select class="segment-asset" aria-label="Clip ${i+1}"><option value="">Choose asset</option>${usable.map(a=>`<option value="${esc(a.id)}" ${a.id===v.asset_id?'selected':''} ${a.width===0||a.review_status!=='approved'?'disabled':''}>${esc(a.file_name)}${a.review_status==='approved'?'':' · rights pending'}</option>`).join('')}</select></div><input class="segment-in" type="number" min="0" step="0.1" value="${Number(v.source_in)||0}" aria-label="Source in seconds"><input class="segment-out" type="number" min="0.1" step="0.1" value="${Number(v.source_out)||20}" aria-label="Source out seconds"><button type="button" class="remove-button" aria-label="Remove clip">×</button></div>`).join('');
    $$('.segment-row',box).forEach(bindSegmentRow);updateSequenceTotal();
  }
  function updateSequenceTotal(){const total=$$('.segment-row',$('#segment-list')).reduce((sum,row)=>sum+Math.max(0,Number(row.querySelector('.segment-out').value)-Number(row.querySelector('.segment-in').value)),0);$('#timeline-total').textContent=`Sequence total: ${total.toFixed(1)}s / ${$('#duration-select').value||'—'}s`;}
  function renumberSegments(){ $$('.segment-index b',$('#segment-list')).forEach((b,i)=>b.textContent=String(i+1).padStart(2,'0')); }
  function renderCaptions(rows=[]) { $('#caption-list').innerHTML=rows.map(captionRow).join(''); bindCaptionRemoval(); }
  function captionRow(c={text:'',start:3,end:6}) { return `<div class="caption-row"><input class="caption-text" maxlength="180" value="${esc(c.text)}" placeholder="Caption line" aria-label="Caption text"><input class="caption-start" type="number" min="0" step="0.1" value="${Number(c.start)||0}" aria-label="Caption start time"><input class="caption-end" type="number" min="0.1" step="0.1" value="${Number(c.end)||3}" aria-label="Caption end time"><button type="button" class="remove-button" aria-label="Remove caption">×</button></div>`; }
  function bindCaptionRemoval(){ $$('.caption-row .remove-button').forEach(b=>b.addEventListener('click',()=>b.closest('.caption-row').remove())); }
  async function addSegment(){
    const id=$('#editor-project').value||state.activeProject;if(!id){toast('Create a project first.','error');return;}
    try{state.assets=await api(`/api/projects/${id}/assets`);const row=document.createElement('div');row.innerHTML=segmentMarkup(state.assets);const segmentRow=row.firstElementChild;$('#segment-list').append(segmentRow);bindSegmentRow(segmentRow);renumberSegments();updateSequenceTotal();}
    catch(e){toast(e.message,'error');}
  }
  function segmentMarkup(assets){return `<div class="segment-row"><div class="segment-index"><b>00</b><select class="segment-asset"><option value="">Choose asset</option>${assets.map(a=>`<option value="${esc(a.id)}" ${a.width===0||a.review_status!=='approved'?'disabled':''}>${esc(a.file_name)}${a.review_status==='approved'?'':' · rights pending'}</option>`).join('')}</select></div><input class="segment-in" type="number" min="0" step="0.1" value="0" aria-label="Source in seconds"><input class="segment-out" type="number" min="0.1" step="0.1" value="10" aria-label="Source out seconds"><button type="button" class="remove-button" aria-label="Remove clip">×</button></div>`;}
  async function saveTimeline(){
    const id=$('#editor-project').value||state.activeProject;const p=state.projects.find(x=>x.id===id);if(!p){toast('Choose a project first.','error');return false;}
    const rows=$$('.segment-row',$('#segment-list'));let time=0;const segments=[];
    for(const row of rows){const asset=row.querySelector('.segment-asset').value;const start=Number(row.querySelector('.segment-in').value);const end=Number(row.querySelector('.segment-out').value);if(!asset||!Number.isFinite(start)||!Number.isFinite(end)||end<=start){toast('Choose an asset and enter a valid source range for every clip.','error');return false;}const duration=end-start;segments.push({asset_id:asset,source_in:start,source_out:end,timeline_start:time,timeline_end:time+duration});time+=duration;}
    const duration=Number($('#duration-select').value);if(Math.abs(time-duration)>.05){toast(`Clip lengths total ${time.toFixed(1)} seconds. Adjust them to exactly ${duration} seconds.`,'error');return false;}
    const captions=$$('.caption-row',$('#caption-list')).map(r=>({text:r.querySelector('.caption-text').value.trim(),start:Number(r.querySelector('.caption-start').value),end:Number(r.querySelector('.caption-end').value)}));
    try{const t={version:1,project_id:id,output:{width:1080,height:1920,fps:30,duration_seconds:duration},hook:$('#hook-text').value.trim(),segments,captions,music_asset_id:$('#music-asset').value||null,style:{caption_color:$('#caption-color').value.toUpperCase(),caption_position:$('#caption-position').value,caption_size:Number($('#caption-size').value)}};await api(`/api/projects/${id}/timeline`,{method:'PUT',body:JSON.stringify(t)});await refresh();toast('Editing plan saved. Rights are checked again before rendering.');return true;}
    catch(e){toast(e.message,'error');return false;}
  }
  function parseSrtTimestamp(value) {
    const m=value.trim().match(/^(\d{2}):(\d{2}):(\d{2})[,.](\d{3})$/);
    return m ? Number(m[1])*3600+Number(m[2])*60+Number(m[3])+Number(m[4])/1000 : NaN;
  }
  async function importSrt(event) {
    const file=event.target.files?.[0]; if(!file)return;
    try {
      const text=(await file.text()).replace(/^\uFEFF/,'').replace(/\r/g,'');
      const imported=text.split(/\n\s*\n/).map(block=>{
        const lines=block.split('\n').filter(Boolean); const index=lines.findIndex(line=>line.includes('-->'));
        if(index<0)return null; const [start,end]=lines[index].split('-->').map(parseSrtTimestamp); const caption=lines.slice(index+1).join(' ').trim();
        return caption&&Number.isFinite(start)&&Number.isFinite(end)&&end>start?{text:caption,start,end}:null;
      }).filter(Boolean);
      if(!imported.length)throw new Error('No valid SRT caption cues were found.');
      $('#caption-list').insertAdjacentHTML('beforeend',imported.map(captionRow).join(''));bindCaptionRemoval();toast(`Imported ${imported.length} caption cues from ${file.name}.`);
    } catch(error){toast(error.message,'error');}
    event.target.value='';
  }
  async function prepareReview(){
    const pId=$('#review-project').value;const p=state.projects.find(x=>x.id===pId);
    if(!p){$('#review-player').innerHTML='<div class="review-empty"><div class="review-play-icon">▷</div><h3>Your next preview will appear here.</h3><p>Render a project from the builder, then return here to review it.</p><button class="text-button" data-view="editor">Open short builder ↗</button></div>';$('#review-meta').textContent='Your export details and rights status will appear here.';return;}
    if(p.render_path){$('#review-player').innerHTML=`<video class="review-video" controls playsinline preload="metadata" src="/api/projects/${encodeURIComponent(p.id)}/preview"></video>`;$('#review-meta').innerHTML=`<strong>${esc(p.title)}</strong><br>${p.target_duration}s · 1080 × 1920 · H.264 / AAC<br>Status: ${esc(p.approval_status||'awaiting human review')}<br>Render: workspace/renders/ · Approve to export to Downloads/<br><span>Watch the entire short and check captions, sound, safe zones and rights notes before deciding.</span>`;}else{$('#review-player').innerHTML='<div class="review-empty"><h3>This project has no completed render yet.</h3><p>Save an editing plan and start the render from the builder.</p></div>';$('#review-meta').textContent='A completed render is required before approval.';}
  }
  async function startRender(){
    const id=$('#editor-project').value||state.activeProject;if(!id){toast('Choose a project first.','error');return;}
    try{const queued=await api(`/api/projects/${id}/render`,{method:'POST',body:'{}'});toast('Rendering your Short locally…');let job=queued;const deadline=Date.now()+180000;while(['queued','validating','rendering'].includes(job.status)&&Date.now()<deadline){await new Promise(resolve=>setTimeout(resolve,650));job=await api(`/api/jobs/${queued.id}`);}if(job.status==='failed'){toast(job.error||'Render failed.','error');return;}if(job.status!=='completed'){toast('Render is taking longer than expected. Check Review & export for its status.','error');return;}await refresh();$('#review-project').value=id;setView('review');prepareReview();toast('Render complete. Watch the preview and record your decision.');}
    catch(e){toast(e.message,'error');}
  }
  async function decision(value){const id=$('#review-project').value;if(!id){toast('Choose a rendered project first.','error');return;}try{const r=await api(`/api/projects/${id}/approval`,{method:'POST',body:JSON.stringify({decision:value,note:$('#approval-note').value.trim()})});await refresh();prepareReview();toast(value==='approved'?(r.export_path?`Approved. Video exported to ${r.export_path}`:'Export approved and saved locally.'):'Export rejected. Revise the plan and render a new version.');}catch(e){toast(e.message,'error');}}

  setupLocalMediaTools();
  document.addEventListener('click', e => {
    const view = e.target.closest('[data-view]'); if(view){e.preventDefault();setView(view.dataset.view);return;}
    if(e.target.closest('#new-project,#empty-create,[data-create]')){modal(true);return;}
  });
  $('#project-form').addEventListener('submit',createProject);
  $('#modal-close').addEventListener('click',()=>modal(false));$('#cancel-modal').addEventListener('click',()=>modal(false));$('#project-modal').addEventListener('click',e=>{if(e.target.id==='project-modal')modal(false);});
  document.addEventListener('keydown',e=>{if(e.key==='Escape')modal(false);if((e.metaKey||e.ctrlKey)&&e.key==='Enter'&&state.activeView==='editor')saveTimeline();});
  $('#scan-assets').addEventListener('click',scanAssets);$('#asset-project').addEventListener('change',renderAssets);
  $('#asset-upload').addEventListener('change',async e=>{const id=$('#asset-project').value||state.activeProject;if(!id){toast('Choose a project before uploading media.','error');e.target.value='';return;}try{await uploadLocal(e.target,`/api/projects/${id}/assets/upload`,id);$('#asset-project').value=id;await renderAssets();await refresh();toast('Media uploaded. Add its source in/out seconds in the builder and record rights before rendering.');}catch(error){toast(error.message,'error');}});
  $('#style-upload').addEventListener('change',async e=>{const id=$('#editor-project').value||state.activeProject;if(!id){toast('Choose a project first.','error');e.target.value='';return;}$('#style-report').textContent='Uploading and analyzing local scene changes…';try{await uploadLocal(e.target,`/api/projects/${id}/style-reference`,id);await loadStyleReference(id);toast('Reference analyzed.');}catch(error){toast(error.message,'error');$('#style-report').textContent=error.message;}});
  $('#editor-project').addEventListener('change',async e=>{state.activeProject=e.target.value;try{state.assets=await api(`/api/projects/${state.activeProject}/assets`);}catch{state.assets=[];}prepareEditor();});
  $('#review-project').addEventListener('change',prepareReview);
  $('#srt-file').addEventListener('change',importSrt);$('#add-segment').addEventListener('click',addSegment);$('#add-caption').addEventListener('click',()=>{$('#caption-list').insertAdjacentHTML('beforeend',captionRow());bindCaptionRemoval();$('.caption-text',$('#caption-list').lastElementChild)?.focus();});
  $('#save-timeline').addEventListener('click',saveTimeline);$('#render-short').addEventListener('click',async()=>{if(await saveTimeline())await startRender();});$('#hook-text').addEventListener('input',e=>$('#hook-counter').textContent=`${e.target.value.length} / 100`);
  $('#duration-select').addEventListener('change',e=>{const id=$('#editor-project').value;const p=state.projects.find(x=>x.id===id);if(p&&Number(e.target.value)!==p.target_duration)toast('Target duration comes from project settings. Create a new project to change it.','error');e.target.value=String(p?.target_duration||30);});
  $('#reject-export').addEventListener('click',()=>decision('rejected'));$('#approve-export').addEventListener('click',()=>decision('approved'));
  $('#help-button').addEventListener('click',()=>toast('Put authorised local footage in workspace/inbox. Create a project, scan, record rights, build a timeline, render and review.'));
  $('#phone-tilt').addEventListener('pointermove',e=>{const r=e.currentTarget.getBoundingClientRect();const x=(e.clientX-r.left)/r.width-.5,y=(e.clientY-r.top)/r.height-.5;e.currentTarget.style.transform=`rotateY(${-13+x*16}deg) rotateX(${3-y*10}deg) rotateZ(${-3+x*2}deg)`;});$('#phone-tilt').addEventListener('pointerleave',e=>e.currentTarget.style.transform='rotateY(-13deg) rotateX(3deg) rotateZ(-3deg)');
  $$('.thumb').forEach(t=>t.addEventListener('click',()=>{$$('.thumb').forEach(b=>b.classList.toggle('active',b===t));const scene=t.dataset.scene;const screen=$('#phone-screen');screen.classList.remove('flip-transition');void screen.offsetWidth;screen.classList.add('flip-transition');screen.style.background=scene='dusk'?'radial-gradient(ellipse at 51% 34%,#edc89188,transparent 34%),radial-gradient(ellipse at 60% 85%,#b9566477,transparent 38%),linear-gradient(160deg,#31354b,#8e5963 52%,#211b2d)':scene==='ember'?'radial-gradient(ellipse at 51% 34%,#ffd57a99,transparent 34%),radial-gradient(ellipse at 60% 85%,#bd423d88,transparent 38%),linear-gradient(160deg,#442a3b,#9a493e 52%,#201621)':'';$('#scene-caption').innerHTML=scene==='dusk'?'POV: the sun<br>sets on the old way.':scene==='ember'?'POV: you chose<br>to start again.':'POV: you chose<br>the harder path.';}));
  const glow=document.createElement('div');glow.className='cursor-glow';document.body.append(glow);window.addEventListener('pointermove',e=>{glow.style.left=`${e.clientX}px`;glow.style.top=`${e.clientY}px`;const card=e.target.closest('.reveal,.project-card,.preview-panel,.workflow-panel');if(card){const r=card.getBoundingClientRect();card.style.setProperty('--mx',`${e.clientX-r.left}px`);card.style.setProperty('--my',`${e.clientY-r.top}px`);}});
  if(location.hash.slice(1)&&views.includes(location.hash.slice(1)))setView(location.hash.slice(1));
  refresh().catch(e=>toast(`Studio could not load: ${e.message}`,'error'));
})();
