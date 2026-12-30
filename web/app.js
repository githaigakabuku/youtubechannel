(() => {
  const $ = (s, root = document) => root.querySelector(s);
  const $$ = (s, root = document) => [...root.querySelectorAll(s)];
  const esc = (v = '') => String(v).replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
  const state = { projects: [], assets: [], sources: [], activeProject: '', activeView: 'overview', localMediaRootId: '', localMediaPath: '', selectedSourcePath: '', providerConfigured: null, publishingProject: '', editorProject: '', editorAssets: [], editorRequest: 0, editorReady: false, editorDirty: false, editorRevision: 0, editorSaving: false, candidateLoading: false };
  const views = ['overview','production','director','projects','assets','editor','review'];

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
    const label = ({overview:'Overview',production:'Live production',director:'Director mode',projects:'Projects',assets:'Asset library',editor:'Short builder',review:'Review & export'})[name];
    $('#crumb-current').textContent = label;
    productionPoll();
    if (name === 'director') loadDirectorList();
    if (name === 'assets') renderAssets();
    if (name === 'editor') prepareEditor();
    if (name === 'review') prepareReview();
    window.location.hash = name;
  }
  const production = {timer:null, request:null, generation:0};
  const productionBytes = value => Number.isFinite(value) ? (value / 1073741824).toFixed(1) + ' GiB' : '—';
  const productionDate = value => {
    if (!value) return '—';
    const date = new Date(/^\d+$/.test(String(value)) ? Number(value)*1000 : value);
    return Number.isFinite(date.getTime()) ? date.toLocaleString() : '—';
  };
  function productionBar(n, total) {
    if (!Number.isFinite(n) || !Number.isFinite(total) || total <= 0) return '';
    return `<progress value="${Math.max(0,Math.min(n,total))}" max="${total}"></progress>`;
  }
  function productionMetric(label, data, subtitle='') {
    const percent = data && data.total ? Math.round(100*data.used/data.total) : null;
    return `<article class="glass production-metric"><span class="muted">${esc(label)}</span><strong>${percent===null?'—':percent+'%'}</strong>${data?productionBar(data.used,data.total):''}<small>${data?esc(productionBytes(data.used)+' used / '+productionBytes(data.total)+' total'): 'Unavailable'}</small><small>${data?esc(productionBytes(data.available)+' available'):esc(subtitle)}</small></article>`;
  }
  const productionEmpty = text => `<div class="timeline-empty">${esc(text)}</div>`;
  const productionBadge = status => `<span class="production-badge" data-status="${esc(status||'draft')}">${esc(status||'draft')}</span>`;
  function showProduction(d) {
    const h=d.host||{};
    $('#production-metrics').innerHTML = `<article class="glass production-metric"><span class="muted">CPU utilization</span><strong>${Number.isFinite(h.cpu_percent)?h.cpu_percent+'%':'—'}</strong>${productionBar(h.cpu_percent,100)}<small>${esc(h.logical_cpus||'—')} logical CPUs</small><small>Host-wide sample</small></article>`
      + productionMetric('RAM',h.memory) + productionMetric('Workspace volume',h.workspace_disk) + productionMetric('Director media volume',h.director_disk,'Mount unavailable');
    $('#production-director').innerHTML = d.director?.length ? d.director.map(row=>{
      const p=row.progress;
      const phase=({narration:'Generating narration',rendering:'Rendering scenes',joining:'Joining video',packaging:'Packaging export',ready:'Media ready'})[p?.stage]||'';
      const counts=p && Number.isFinite(p.completed)&&Number.isFinite(p.total) ? `${p.completed} / ${p.total} ${p.stage==='narration'?'narrated':'rendered'} scenes` : '';
      const duration=p && Number.isFinite(p.rendered_seconds)&&Number.isFinite(p.target_seconds) ? `${p.rendered_seconds} / ${p.target_seconds} seconds rendered` : '';
      return `<div class="production-row"><div class="production-row-top"><strong>${esc(row.title)}</strong>${productionBadge(row.status)}</div><small>${esc(row.action||'Not started')} · ${esc(productionDate(row.started_at))}</small>${p?`<div class="production-phase">${esc(phase)} · ${esc(counts)}</div>${productionBar(p.completed,p.total)}<small>${esc(duration)} · ${esc(productionDate(p.updated_at))}</small>`:row.status==='running'?'<small>Waiting for worker telemetry…</small>':''}${row.master_bytes? `<small>Master: ${esc(productionBytes(row.master_bytes))}</small>`:''}</div>`;
    }).join('') : productionEmpty(d.director_available?'No Director productions yet.':'Director storage unavailable.');
    $('#production-jobs').innerHTML = d.jobs?.length ? d.jobs.map(j=>`<div class="production-row"><div class="production-row-top"><strong>${esc(j.title)}</strong>${productionBadge(j.status)}</div><small>Started ${esc(productionDate(j.started_at))}</small>${j.finished_at?`<small>Finished ${esc(productionDate(j.finished_at))}</small>`:''}</div>`).join('') : productionEmpty(d.database_available?'No Studio render jobs.':'Studio database unavailable.');
    $('#production-publishing').innerHTML = d.publishing?.length ? d.publishing.map(j=>`<div class="production-row"><div class="production-row-top"><strong>${esc(j.title)}</strong>${productionBadge(j.status)}</div><small>${esc(j.platform)} · ${esc(productionDate(j.scheduled_at))}</small></div>`).join('') : productionEmpty(d.queue_available?'Nothing in the publishing queue.':'Publishing queue unavailable.');
    $('#production-activity').innerHTML = d.mcp_activity?.length ? d.mcp_activity.map(e=>`<div class="production-row production-row-top"><div><strong>${esc(e.tool)}</strong><small>${esc(productionDate(e.at))}</small></div>${productionBadge(e.status)}</div>`).join('') : productionEmpty('No MCP activity recorded yet.');
    $('#production-connection').textContent='Live · Last sample '+productionDate(d.sampled_at)+' · Refreshes every 3 seconds';
    $('#production-connection').classList.remove('production-offline');
  }
  function productionPoll() {
    clearTimeout(production.timer);
    production.request?.abort();
    const generation=++production.generation;
    if (state.activeView!=='production'||document.hidden) return;
    const poll=async()=>{
      const controller=new AbortController();
      production.request=controller;
      const timeout=setTimeout(()=>controller.abort(),10000);
      try {
        const data=await api('/api/production',{signal:controller.signal,cache:'no-store'});
        if(generation===production.generation) showProduction(data);
      } catch(e) {
        if(generation===production.generation){
          $('#production-connection').textContent='Connection unavailable · Showing last successful sample, if any.';
          $('#production-connection').classList.add('production-offline');
        }
      } finally {
        clearTimeout(timeout);
        if(generation===production.generation) production.timer=setTimeout(poll,3000);
      }
    };
    poll();
  }
  $('#production-refresh').addEventListener('click',productionPoll);
  document.addEventListener('visibilitychange',productionPoll);
  function modal(open) { $('#project-modal').hidden = !open; if (open) setTimeout(() => $('#project-title').focus(), 30); }
  function projectCard(p) {
    const progress = p.status === 'rendering' ? 'RENDERING' : p.approval_status === 'approved' ? 'APPROVED' : p.render_path ? 'REVIEW' : p.timeline ? 'EDITING' : 'DRAFT';
    const date = new Date(Number(p.updated_at) * 1000).toLocaleDateString(undefined, { month:'short', day:'numeric' });
    return `<article class="project-card glass" data-project-card="${esc(p.id)}" tabindex="0" role="button" aria-label="Open project ${esc(p.title)}"><div class="project-art"><span class="project-status">${progress}</span><span class="art-label">${p.channel_profile==='documentary'?'DOCUMENTARY':'POV STORY'} · ${p.target_duration}s</span></div><h3 class="project-title">${esc(p.title)}</h3><p class="project-subtitle">${esc(p.channel_profile.replaceAll('_',' '))} · ${p.target_duration}s · ${p.channel_profile==='documentary'?'landscape':'vertical'}</p><div class="project-card-bottom"><span>UPDATED ${date.toUpperCase()}</span><span class="project-open">Open project ↗</span></div></article>`;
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
      const options = state.projects.map(p => `<option value="${esc(p.id)}">${esc(p.title)}</option>`).join('');
      el.innerHTML = `<option value="">Choose a project</option>${options}`;
      if ([...el.options].some(o => o.value === previous)) el.value = previous;
    }
    $$('.project-card').forEach(card => {
      const open = () => { const id=card.dataset.projectCard; if(!canSwitchEditor(id))return; state.activeProject=id; $('#editor-project').value=id; $('#asset-project').value=id; setView('editor'); };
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
    $('#latest-jobs').innerHTML=jobs.map(job=>{const stateClass=job.status==='completed'?'done':job.status==='failed'?'failed':['queued','validating','rendering'].includes(job.status)?'running':'';const time=new Date(Number(job.started_at)*1000).toLocaleString(undefined,{month:'short',day:'numeric',hour:'2-digit',minute:'2-digit'});return `<div class="job-row"><span class="job-title">${esc(job.title)}</span><span class="job-state ${stateClass}"><i></i>${esc(job.status)}${job.approval_status==='approved'?' · approved':''}</span><span class="job-time">${time}</span><span class="job-profile">Local MP4</span>${job.error?`<span class="job-error">${esc(job.error)}</span>`:''}</div>`;}).join('');
  }
  function selectedProject() { return $('#asset-project').value || $('#editor-project').value || $('#review-project').value || state.activeProject; }
  async function createProject(ev) {
    ev.preventDefault();
    if(!canSwitchEditor(''))return;
    try {
      const p = await api('/api/projects', { method:'POST', body:JSON.stringify({ title:$('#project-title').value.trim(), channel_profile:Number($('#project-duration').value)>180?'documentary':'pov_story', target_duration:Number($('#project-duration').value) }) });
      state.activeProject = p.id; modal(false); $('#project-form').reset(); await refresh(); $('#editor-project').value = p.id; setView('editor'); toast('Project created. Add your opening hook when you’re ready.');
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
    const ref=await api(`/api/projects/${projectId}/style-reference`);if($('#editor-project').value!==projectId)return;if(!ref){box.innerHTML='<div>No reference analyzed for this project yet.</div>';return;}
    const r=ref.report;box.innerHTML=`<div class="style-report-head"><strong>${esc(ref.file_name)}</strong><video controls playsinline preload="metadata" src="/api/projects/${encodeURIComponent(projectId)}/style-reference/preview"></video></div><p>${r.duration_seconds.toFixed(1)} sec · ${esc(r.resolution)} · ${r.scene_changes.length} detected cuts · average shot ${r.average_shot_seconds.toFixed(1)} sec</p><p><strong>Scene changes:</strong> ${r.scene_changes.length?r.scene_changes.map(t=>`${t.toFixed(1)}s`).join(' · '):'No strong cuts detected'}</p>${r.caption_samples?.length?`<p><strong>Caption text samples (OCR):</strong><br>${r.caption_samples.map(x=>esc(x)).join('<br>')}</p>`:'<p>No caption text detected in sampled frames.</p>'}<p>${esc(r.analysis_note)}</p><button type="button" class="secondary-button small" id="apply-reference-rhythm">Use scene rhythm in sequence</button>`;
    $('#apply-reference-rhythm').addEventListener('click',()=>applyReferenceRhythm(r));
  }
  function applyReferenceRhythm(report){
    const project=state.projects.find(x=>x.id===($('#editor-project').value||state.activeProject));if(!project)return;
    if(!state.editorReady || state.editorSaving || state.candidateLoading)return;
    if($$('.segment-row').some(row=>row.querySelector('.segment-asset').value) && !window.confirm('Replace the current sequence with empty reference-timing slots? Existing captions may need retiming.'))return;
    const duration=Number($('#duration-select').value),bounds=[0,...report.scene_changes.filter(t=>t>0&&t<report.duration_seconds),report.duration_seconds];
    let shots=bounds.slice(1).map((end,i)=>end-bounds[i]).filter(x=>x>0.2);if(shots.length>10){const stride=shots.length/10;shots=Array.from({length:10},(_,i)=>shots.slice(Math.floor(i*stride),Math.floor((i+1)*stride)).reduce((a,b)=>a+b,0));}
    const scale=duration/shots.reduce((a,b)=>a+b,0);let used=0;const rows=shots.map((s,i)=>{const part=i===shots.length-1?duration-used:Math.round(s*scale*10)/10;used+=part;return {asset_id:'',source_in:0,source_out:part};});renderSegments(rows);markEditorDirty();toast('Scene rhythm copied as editable clip slots. Choose your own approved footage for each slot.');
  }
  function canSwitchEditor(id) {
    if(state.editorSaving||state.candidateLoading){toast('Wait for the current editing operation to finish.','error');return false;}
    return !state.editorDirty || state.editorProject===id || window.confirm('Discard unsaved edits before switching projects?');
  }
  function markEditorDirty() {
    if(!state.editorReady)return;
    state.editorDirty=true;state.editorRevision++;
    $('#editor-save-state').textContent='Unsaved changes';
  }
  function setEditorReady(ready) {
    state.editorReady=ready;
    for(const selector of ['#save-timeline','#render-short','#add-segment','#add-caption','#clear-captions','#srt-file','#hook-text','#caption-color','#caption-position','#caption-size','#music-asset','#srt-timing-mode'])$(selector).disabled=!ready;
    $$('.segment-row input,.segment-row select,.segment-row button,.caption-row input,.caption-row button').forEach(el=>el.disabled=!ready);
  }
  function setEditorSaved() {
    state.editorDirty=false;
    $('#editor-save-state').textContent='Editing plan saved';
  }
  function updateEditorMusic(assets,selected) {
    const music=$('#music-asset');
    music.innerHTML=`<option value="">No music track</option>${assets.filter(a=>a.width===0&&a.has_audio).map(a=>`<option value="${esc(a.id)}" ${selected===a.id?'selected':''}>${esc(a.file_name)}${a.review_status==='approved'?'':' · rights pending'}</option>`).join('')}`;
  }
  async function prepareEditor(force=false) {
    if(!force&&(state.candidateLoading||state.editorSaving))return;
    const pId=$('#editor-project').value;
    const request=++state.editorRequest;
    const same=state.editorProject===pId;
    const preserve=same&&state.editorReady&&state.editorDirty&&!force;
    if(!preserve) {
      state.editorProject=pId;state.editorDirty=false;setEditorReady(false);
      $('#editor-save-state').textContent=pId?'Loading editing plan…':'Choose a project';
      // Never display the previous project's source or editable timeline while loading.
      $('#source-list').textContent='';$('#style-report').textContent='';
      $('#segment-list').textContent='';$('#caption-list').textContent='';
      $('#hook-text').value='';$('#hook-counter').textContent='0 / 100';
      updateSequenceTotal();
    }
    if(!pId)return;
    try {
      const [p,assets]=await Promise.all([api(`/api/projects/${pId}`),api(`/api/projects/${pId}/assets`)]);
      if(request!==state.editorRequest||$('#editor-project').value!==pId)return;
      state.editorAssets=assets;
      const cached=state.projects.findIndex(x=>x.id===pId);if(cached!==-1)state.projects[cached]=p;
      if(preserve) {
        // Update rights/asset choices without discarding the current source trims.
        $$('.segment-row').forEach(row=>{const select=row.querySelector('.segment-asset');select.innerHTML=segmentOptions(assets,select.value);updateSegmentLimits(row);});
        updateEditorMusic(assets,$('#music-asset').value);
        $('#music-asset').disabled=p.channel_profile==='documentary';
      } else {
        const duration=$('#duration-select'),value=String(p.target_duration);
        if(![...duration.options].some(o=>o.value===value))duration.add(new Option(`${value} seconds`,value));
        duration.value=value;
        $('#hook-text').value=p.timeline?.hook||'';$('#hook-counter').textContent=`${$('#hook-text').value.length} / 100`;
        renderSegments(p.timeline?.segments||[]);renderCaptions(p.timeline?.captions||[]);
        $('#caption-color').value=p.timeline?.style?.caption_color||'#ffffff';
        $('#caption-position').value=p.timeline?.style?.caption_position||'lower';
        $('#caption-size').value=p.timeline?.style?.caption_size||58;
        $('#srt-timing-mode').value='output';
        updateEditorMusic(assets,p.timeline?.music_asset_id);
        $('#music-asset').disabled=p.channel_profile==='documentary';
        setEditorReady(true);
        $('#music-asset').disabled=p.channel_profile==='documentary';
        $('#editor-save-state').textContent=p.timeline?'Editing plan saved':'New editing plan';
      }
      updateSequenceTotal();
      loadStyleReference(pId).catch(e=>toast(e.message,'error'));
      loadSources(pId).catch(e=>toast(e.message,'error'));
    } catch(error) {
      if(request===state.editorRequest){$('#editor-save-state').textContent='Could not load editing plan';toast(error.message,'error');}
    }
  }
  async function loadSources(projectId){
    const sources=await api(`/api/projects/${projectId}/sources`);
    if($('#editor-project').value!==projectId)return;
    state.sources=sources;renderSources(projectId);
  }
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
          <div class="section-title-row"><div><h4>Moment suggestions</h4><p>Local analysis is the default: rank the transcript on your device without an OpenAI key or per-job API charge. Scores are editorial estimates, not predictions of views.</p></div></div>
          <details id="paid-provider-settings">
          <summary>Optional paid OpenAI ranking</summary>
          <p class="field-hint">This mode sends transcript text to OpenAI, not your video. Select it explicitly when analyzing a source.</p>
          <p id="provider-status" class="provider-status" role="status" aria-live="polite">Checking optional provider setup…</p>
          <form id="provider-settings-form">
            <label for="openai-api-key">OpenAI API key</label>
            <input id="openai-api-key" name="api_key" type="password" autocomplete="new-password" spellcheck="false" maxlength="512" placeholder="Paste your key here" required>
            <label for="openai-model">Model</label>
            <input id="openai-model" name="model" type="text" maxlength="100" value="gpt-6.2-sol" required>
            <label for="openai-max-cost">Maximum AI spend per analysis job (USD)</label>
            <input id="openai-max-cost" name="max_cost_usd" type="number" min="0.01" step="0.01" value="1.00" required>
            <p class="field-hint">Checking sends a small test request to OpenAI and may incur a small charge. A successful key is kept in server memory only until YouCash restarts.</p>
            <button type="submit" class="secondary-button small" id="check-openai">Check connection &amp; save</button>
          </form>
          </details>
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
    loadLocalMediaRoots().catch(showLocalMediaError);
    loadProviderStatus().catch(error => {
      $('#provider-status').textContent = `Could not read provider status: ${error.message}`;
      $('#provider-status').classList.add('error');
    });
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
    const status = await api('/api/provider/openai');
    state.providerConfigured = status.configured;
    const limit = status.max_cost_usd == null ? '' : ` · $${Number(status.max_cost_usd).toFixed(2)} per job`;
    $('#provider-status').textContent = status.configured
      ? `Configured (${status.model || 'OpenAI model'}${limit}).`
      : 'Not configured. Local ranking remains available without a key.';
    $('#provider-status').classList.toggle('configured', status.configured);
    if (status.model) $('#openai-model').value = status.model;
    if (status.max_cost_usd != null) $('#openai-max-cost').value = Number(status.max_cost_usd).toFixed(2);
  }
  async function checkOpenAiSettings(event) {
    event.preventDefault();
    const form = event.currentTarget;
    const data = new FormData(form);
    const button = $('#check-openai');
    const status = $('#provider-status');
    button.disabled = true;
    status.classList.remove('error', 'configured');
    status.textContent = 'Checking the API key with OpenAI…';
    try {
      const result = await api('/api/provider/openai/check', {
        method: 'POST',
        body: JSON.stringify({
          api_key: data.get('api_key'),
          model: String(data.get('model')).trim(),
          max_cost_usd: Number(data.get('max_cost_usd'))
        })
      });
      state.providerConfigured = true;
      $('#openai-api-key').value = '';
      status.textContent = `Connection passed. ${result.model} is ready with a $${Number(result.max_cost_usd).toFixed(2)} per-job limit. Key held in server memory only.`;
      status.classList.add('configured');
      toast('OpenAI connection verified. Choose paid OpenAI ranking on a source if you want to use it.');
    } catch (error) {
      status.textContent = `Connection check failed: ${error.message}`;
      status.classList.add('error');
    } finally {
      button.disabled = false;
    }
  }
  function renderSources(projectId) {
    const box = $('#source-list');
    if (!state.sources.length) { box.innerHTML='<div class="timeline-empty">No long source registered for this project.</div>'; return; }
    box.innerHTML=state.sources.map(source=>{
      const running = ['queued','running'].includes(source.analysis_state);
      return `<article class="source-card" data-source="${esc(source.id)}">
        <div class="source-card-head"><div><strong>${esc(source.file_name)}</strong><p>${(source.duration_ms/1000/60).toFixed(1)} min · ${source.width} × ${source.height} · ${formatBytes(source.file_size)}</p></div><span class="rights-badge">${esc(source.analysis_state||'not analyzed').replaceAll('_',' ')}</span></div>
        <div class="source-actions"><label class="analysis-mode-label">Ranking mode<select class="analysis-mode" ${running?'disabled':''} aria-label="Ranking mode for ${esc(source.file_name)}"><option value="local" selected>Local · no API cost</option><option value="openai">OpenAI · paid API</option></select></label><button type="button" class="secondary-button small" data-start-analysis="${esc(source.id)}" ${running?'disabled':''}>${running?'Analysis running…':'Analyze / resume'}</button><span class="source-job-state" data-job-state>${esc(source.analysis_error||'')}</span></div>
        <video class="source-preview" controls playsinline preload="metadata" src="/api/sources/${encodeURIComponent(source.id)}/preview" aria-label="Preview source ${esc(source.file_name)}"></video><div class="candidate-list" data-candidates></div></article>`;
    }).join('');
    box.querySelectorAll('[data-start-analysis]').forEach(button=>button.addEventListener('click',()=>startAnalysis(projectId,button.dataset.startAnalysis)));
    box.querySelectorAll('.source-card').forEach(card=>{
      const src=state.sources.find(x=>x.id===card.dataset.source);
      if(src?.analysis_state==='completed')loadCandidates(src.id).catch(e=>toast(e.message,'error'));
      else if((src?.analysis_state==='queued'||src?.analysis_state==='running')&&src.analysis_job_id)pollAnalysis(projectId,src.id,src.analysis_job_id);
    });
  }
  async function startAnalysis(projectId,sourceId) {
    const card=$(`[data-source="${CSS.escape(sourceId)}"]`);
    if(!card)return;
    const mode=card.querySelector('.analysis-mode').value;
    if(mode==='openai' && state.providerConfigured===false) {
      $('#paid-provider-settings').open=true;
      $('#openai-api-key').focus();
      toast('Configure the optional paid provider, or choose Local to run without an API key.','error');
      return;
    }
    if(mode==='openai' && !window.confirm('Send transcript text to OpenAI for candidate ranking? API charges may apply up to the configured per-job spend limit.'))return;
    const button=card.querySelector('[data-start-analysis]');
    button.disabled=true;
    card.querySelector('.analysis-mode').disabled=true;
    try {
      const job=await api(`/api/sources/${encodeURIComponent(sourceId)}/analyze`,{method:'POST',body:JSON.stringify({mode})});
      pollAnalysis(projectId,sourceId,job.id);
    } catch(error) {
      button.disabled=false;
      card.querySelector('.analysis-mode').disabled=false;
      toast(error.message,'error');
    }
  }
  async function pollAnalysis(projectId,sourceId,jobId) {
    const card=$(`[data-source="${CSS.escape(sourceId)}"]`);
    if(!card)return;
    try {
      const job=await api(`/api/analysis-jobs/${encodeURIComponent(jobId)}`);
      if($('#editor-project').value!==projectId)return;
      card.querySelector('[data-job-state]').textContent=`${job.stage.replaceAll('_',' ')} · ${Math.round(job.progress*100)}%`;
      if(job.state==='completed') {
        await loadSources(projectId);
        toast('Analysis complete. Review the candidate moments.');
        return;
      }
      if(job.state==='awaiting_provider'||job.state==='failed') {
        await loadSources(projectId);
        const refreshed=$(`[data-source="${CSS.escape(sourceId)}"]`);
        if(refreshed)refreshed.querySelector('[data-job-state]').textContent=job.error||job.state;
        return;
      }
      setTimeout(()=>pollAnalysis(projectId,sourceId,jobId),2500);
    } catch(error) { toast(error.message,'error'); }
  }
  function candidateBounds(candidate) {
    const start_ms=Number(candidate.start_ms), suggestedEnd=Number(candidate.end_ms);
    const duration_seconds=Math.min(180,Math.floor((suggestedEnd-start_ms)/1000));
    if(!Number.isInteger(start_ms)||!Number.isInteger(suggestedEnd)||start_ms<0||duration_seconds<20)throw new Error('Candidate must contain at least 20 valid source seconds.');
    return {start_ms,end_ms:start_ms+duration_seconds*1000,duration_seconds};
  }
  async function loadCandidates(sourceId) {
    const candidates=await api(`/api/sources/${encodeURIComponent(sourceId)}/candidates`);
    const card=$(`[data-source="${CSS.escape(sourceId)}"]`);
    if(!card)return;
    const box=card.querySelector('[data-candidates]');
    box.innerHTML=candidates.length?`<h4>Candidate moments (${candidates.length})</h4><p class="field-hint">Review the suggested source ranges. Scores measure editorial relevance only; they do not predict performance.</p>${candidates.map((c,i)=>{
      const provider=String(c.provider||'');
      const method=provider==='local'||provider.startsWith('local:')?'Local heuristic':provider==='openai'||provider.startsWith('openai:')?'OpenAI ranking':'Editorial ranking';
      let cut;
      try{cut=candidateBounds(c);}catch{return '';}
      return `<article class="candidate-card"><div><strong>${String(i+1).padStart(2,'0')} · Source ${formatClock(cut.start_ms)}–${formatClock(cut.end_ms)}</strong><span class="candidate-score">${method} · ${Math.round(c.score*100)}/100</span></div><p class="cut-duration">Short: ${cut.duration_seconds}s · Output begins at 0:00</p><p>${esc(c.why_watch)}</p><p class="candidate-hook">Hook idea: ${esc(c.hook)}</p>${c.context_needed?`<small>Context: ${esc(c.context_needed)}</small>`:''}<div><button type="button" class="secondary-button small" data-preview-candidate="${esc(c.id)}">Preview moment</button> <button type="button" class="create-button small" data-use-candidate="${esc(c.id)}">Use this moment</button></div></article>`;
    }).join('')}`:'<div class="timeline-empty">No usable candidates yet. Run Analyze / resume.</div>';
    box.querySelectorAll('[data-preview-candidate]').forEach(button=>button.addEventListener('click',()=>{
      const candidate=candidates.find(c=>c.id===button.dataset.previewCandidate);previewMoment(card.querySelector('video'),candidateBounds(candidate));
    }));
    box.querySelectorAll('[data-use-candidate]').forEach(button=>button.addEventListener('click',()=>useCandidate(candidates.find(c=>c.id===button.dataset.useCandidate),button)));
  }
  function formatClock(ms) {
    const total=Math.floor(Number(ms)/1000),h=Math.floor(total/3600),m=Math.floor(total%3600/60),s=total%60,fraction=Math.round(Number(ms)%1000);
    return `${h?`${h}:${String(m).padStart(2,'0')}`:m}:${String(s).padStart(2,'0')}${fraction?`.${String(fraction).padStart(3,'0')}`:''}`;
  }
  const momentPreviews=new WeakMap();
  function previewMoment(video,{start_ms,end_ms}) {
    momentPreviews.get(video)?.abort();
    const controller=new AbortController(),opts={signal:controller.signal};
    momentPreviews.set(video,controller);
    video.pause();
    const start=start_ms/1000,end=end_ms/1000;
    const fail=message=>{controller.abort();toast(message,'error');};
    const begin=()=>{
      if(!video.isConnected)return controller.abort();
      if(Math.abs(video.currentTime-start)>.08)return fail('Could not seek to the candidate start.');
      video.addEventListener('timeupdate',()=>{
        if(video.currentTime>=end){video.pause();video.currentTime=end;controller.abort();}
      },opts);
      video.play().catch(()=>{if(!controller.signal.aborted)toast('Preview positioned at the candidate start. Press Play to watch.');});
    };
    const seek=()=>{
      if(!video.isConnected)return controller.abort();
      if(!Number.isFinite(video.duration)||start>=video.duration||end>video.duration+.1)return fail('Candidate is outside the available video.');
      try {
        video.currentTime=start;
        if(video.seeking)video.addEventListener('seeked',begin,{...opts,once:true});
        else begin();
      }catch(error){fail(error.message);}
    };
    video.addEventListener('error',()=>fail('Could not load the source preview.'),{...opts,once:true});
    if(video.readyState>=1)seek();else{video.addEventListener('loadedmetadata',seek,{...opts,once:true});video.load();}
  }
  async function useCandidate(candidate,button){
    if(state.candidateLoading||state.editorSaving||!state.editorReady)return;
    const id=$('#editor-project').value;
    const project=state.projects.find(p=>p.id===id);
    if((state.editorDirty||project?.timeline)&&!window.confirm('Replace this project’s current editing plan (including captions and hook) with the selected moment?'))return;
    state.candidateLoading=true;button.disabled=true;setEditorReady(false);
    let applied=false;
    try {
      const cut=candidateBounds(candidate);
      await api(`/api/candidates/${encodeURIComponent(candidate.id)}/use`,{method:'POST',body:JSON.stringify(cut)});
      applied=true;state.editorDirty=false;
      await prepareEditor(true);
      refresh().catch(error=>toast(error.message,'error'));
      toast(`Loaded source ${formatClock(cut.start_ms)}–${formatClock(cut.end_ms)}. Captions now use Short-relative times.`);
    }catch(error){toast(error.message,'error');}
    finally{state.candidateLoading=false;button.disabled=false;if(!applied)setEditorReady(true);}
  }
  function segmentOptions(assets,selected='') {
    const missing=selected&&!assets.some(a=>a.id===selected);
    return `<option value="">Choose asset</option>${missing?`<option value="${esc(selected)}" selected>Missing asset</option>`:''}${assets.map(a=>`<option value="${esc(a.id)}" ${a.id===selected?'selected':''} ${a.id!==selected&&(a.width===0||a.review_status!=='approved')?'disabled':''}>${esc(a.file_name)}${a.width===0?' · audio only':a.review_status==='approved'?'':' · rights pending'}</option>`).join('')}`;
  }
  function segmentMarkup(v,i=0) {
    return `<div class="segment-row"><div class="segment-index"><b>${String(i+1).padStart(2,'0')}</b><select class="segment-asset" aria-label="Clip ${i+1}">${segmentOptions(state.editorAssets,v.asset_id)}</select></div><input class="segment-in" type="number" min="0" step="0.001" value="${esc(v.source_in??0)}" aria-label="Original source in seconds"><input class="segment-out" type="number" min="0.001" step="0.001" value="${esc(v.source_out??20)}" aria-label="Original source out seconds"><button type="button" class="remove-button" aria-label="Remove clip">×</button><span class="segment-output field-hint"></span></div>`;
  }
  function updateSegmentLimits(row) {
    const asset=state.editorAssets.find(a=>a.id===row.querySelector('.segment-asset').value);
    const inputs=[row.querySelector('.segment-in'),row.querySelector('.segment-out')];
    inputs.forEach(input=>{if(asset)input.max=asset.duration;else input.removeAttribute('max');});
  }
  function bindSegment(row) {
    row.querySelector('.remove-button').addEventListener('click',()=>{row.remove();renumberSegments();updateSequenceTotal();markEditorDirty();});
    row.querySelectorAll('.segment-in,.segment-out').forEach(input=>input.addEventListener('input',updateSequenceTotal));
    row.querySelector('.segment-asset').addEventListener('change',()=>updateSegmentLimits(row));
    updateSegmentLimits(row);
  }
  function renderSegments(existing=[]) {
    const box=$('#segment-list');
    if(!state.editorAssets.length&&!existing.length){box.innerHTML='<div class="timeline-empty">Scan your inbox in Asset library to load project clips.</div>';updateSequenceTotal();return;}
    const values=existing.length?existing:[{asset_id:'',source_in:0,source_out:Math.min(Number($('#duration-select').value)||20,state.editorAssets.find(a=>a.width>0)?.duration||20)}];
    box.innerHTML=values.map(segmentMarkup).join('');
    $$('.segment-row',box).forEach(bindSegment);updateSequenceTotal();
  }
  const secondsToMs=value=>value===''?NaN:Math.round(Number(value)*1000);
  const clockSeconds=ms=>formatClock(ms);
  function readSegments() {
    return $$('.segment-row',$('#segment-list')).map(row=>({
      asset_id:row.querySelector('.segment-asset').value,
      source_in:secondsToMs(row.querySelector('.segment-in').value),
      source_out:secondsToMs(row.querySelector('.segment-out').value)
    }));
  }
  function updateSequenceTotal() {
    let total=0;
    $$('.segment-row',$('#segment-list')).forEach(row=>{
      const start=secondsToMs(row.querySelector('.segment-in').value),end=secondsToMs(row.querySelector('.segment-out').value);
      const length=Number.isFinite(start)&&Number.isFinite(end)&&end>start?end-start:0;
      row.querySelector('.segment-output').textContent=length?`Short output: ${clockSeconds(total)}–${clockSeconds(total+length)} (${length/1000}s)`:'Enter a valid source range.';
      total+=length;
    });
    $('#timeline-total').textContent=`Sequence total: ${total/1000}s / ${$('#duration-select').value||'—'}s`;
  }
  function renumberSegments(){ $$('.segment-index b',$('#segment-list')).forEach((b,i)=>{b.textContent=String(i+1).padStart(2,'0');b.nextElementSibling.setAttribute('aria-label',`Clip ${i+1}`);}); }
  function renderCaptions(rows=[]) { $('#caption-list').innerHTML=rows.map(captionRow).join(''); bindCaptionRemoval(); }
  function captionRow(c={text:'',start:0,end:3}) {
    return `<div class="caption-row"><input class="caption-text" maxlength="180" value="${esc(c.text)}" placeholder="Caption line" aria-label="Caption text"><input class="caption-start" type="number" min="0" step="0.001" value="${esc(c.start??0)}" aria-label="Short output caption start seconds"><input class="caption-end" type="number" min="0.001" step="0.001" value="${esc(c.end??3)}" aria-label="Short output caption end seconds"><button type="button" class="remove-button" aria-label="Remove caption">×</button></div>`;
  }
  function bindCaptionRemoval(){ $$('.caption-row .remove-button').forEach(b=>b.onclick=()=>{b.closest('.caption-row').remove();markEditorDirty();}); }
  function readCaptions() {
    return $$('.caption-row',$('#caption-list')).map(r=>({text:r.querySelector('.caption-text').value.trim(),start:secondsToMs(r.querySelector('.caption-start').value)/1000,end:secondsToMs(r.querySelector('.caption-end').value)/1000}));
  }
  function addCaption() {
    if(!state.editorReady)return;
    const duration=Number($('#duration-select').value);
    const start=Math.max(0,...readCaptions().map(c=>Number.isFinite(c.end)?c.end:0));
    if(start>=duration){toast('No time remains after the last caption. Edit or remove a caption before adding another.','error');return;}
    $('#caption-list').insertAdjacentHTML('beforeend',captionRow({text:'',start,end:Math.min(duration,start+3)}));
    bindCaptionRemoval();markEditorDirty();$('.caption-text',$('#caption-list').lastElementChild)?.focus();
  }
  function clearCaptions() {
    if(!state.editorReady||!$('.caption-row'))return;
    if(window.confirm('Remove all captions from this editing plan?')){renderCaptions([]);markEditorDirty();}
  }
  async function addSegment() {
    const id=$('#editor-project').value;
    if(!id||!state.editorReady)return;
    try {
      const assets=await api(`/api/projects/${id}/assets`);
      if($('#editor-project').value!==id||!state.editorReady)return;
      state.editorAssets=assets;
      if(!assets.some(a=>a.width>0)){toast('Add a video asset before adding a clip.','error');return;}
      $('#segment-list .timeline-empty')?.remove();
      $('#segment-list').insertAdjacentHTML('beforeend',segmentMarkup({asset_id:'',source_in:0,source_out:10}));
      const row=$('#segment-list').lastElementChild;bindSegment(row);renumberSegments();updateSequenceTotal();markEditorDirty();
    }catch(error){toast(error.message,'error');}
  }
  function validateCaptionCues(rows,duration) {
    const cues=rows.map((cue,i)=>({...cue,text:cue.text.trim(),row:i+1})).sort((a,b)=>a.start-b.start||a.end-b.end);
    let previous=null;
    for(const cue of cues) {
      if(!cue.text || [...cue.text].length>180)throw new Error(`Caption ${cue.row}: use 1–180 characters.`);
      if(!Number.isFinite(cue.start)||!Number.isFinite(cue.end)||cue.start<0||cue.end<=cue.start||cue.end>duration)throw new Error(`Caption ${cue.row}: times must stay within 0–${duration}s of the Short and end after the start.`);
      if(previous&&cue.start<previous.end)throw new Error(`Captions ${previous.row} and ${cue.row} overlap. Adjust their output times so only one appears at once.`);
      previous=cue;
    }
    return cues.map(({text,start,end})=>({text,start,end}));
  }
  async function saveTimeline() {
    const id=$('#editor-project').value;
    if(!id||!state.editorReady||state.editorProject!==id||state.editorSaving||state.candidateLoading){toast('Wait until a project’s editing plan is ready.','error');return false;}
    const duration=Number($('#duration-select').value);
    let time=0;const segments=[];
    try {
      const rows=readSegments();
      if(!rows.length)throw new Error('Add at least one video clip.');
      rows.forEach((row,i)=>{
        const asset=state.editorAssets.find(a=>a.id===row.asset_id);
        const {source_in:start,source_out:end}=row;
        if(!asset||asset.width===0||!Number.isFinite(start)||!Number.isFinite(end)||start<0||end<=start)throw new Error(`Clip ${i+1}: choose a video and enter a valid original source range.`);
        if(end>Math.round(asset.duration*1000)+50)throw new Error(`Clip ${i+1}: source out exceeds the available ${asset.duration.toFixed(3)}s video.`);
        const length=end-start;segments.push({asset_id:asset.id,source_in:start/1000,source_out:end/1000,timeline_start:time/1000,timeline_end:(time+length)/1000});
        time+=length;
      });
      if(time!==duration*1000)throw new Error(`Clip lengths total ${time/1000} seconds. Adjust them to exactly ${duration} seconds.`);
      const captions=validateCaptionCues(readCaptions(),duration);
      const revision=state.editorRevision;
      state.editorSaving=true;
      const documentary=state.projects.find(p=>p.id===id)?.channel_profile==='documentary';
      const t={version:1,project_id:id,output:{width:documentary?1920:1080,height:documentary?1080:1920,fps:30,duration_seconds:duration},hook:$('#hook-text').value.trim(),segments,captions,music_asset_id:$('#music-asset').value||null,style:{caption_color:$('#caption-color').value.toUpperCase(),caption_position:$('#caption-position').value,caption_size:Number($('#caption-size').value)}};
      await api(`/api/projects/${id}/timeline`,{method:'PUT',body:JSON.stringify(t)});
      if(state.editorProject===id&&state.editorRevision===revision)setEditorSaved();
      refresh().catch(error=>toast(error.message,'error'));
      if(state.editorRevision!==revision){toast('Earlier edits saved; newer changes still need saving.','error');return false;}
      toast('Editing plan saved. Rights are checked again before rendering.');return id;
    }catch(error){toast(error.message,'error');return false;}
    finally{state.editorSaving=false;}
  }
  function parseSrtTimestamp(value) {
    const m=value.trim().match(/^(\d{2,}):(\d{2}):(\d{2})[,.](\d{3})$/);
    return m&&Number(m[2])<60&&Number(m[3])<60 ? Number(m[1])*3600000+Number(m[2])*60000+Number(m[3])*1000+Number(m[4]) : NaN;
  }
  function parseSrt(text) {
    return text.replace(/^\uFEFF/,'').replace(/\r/g,'').trim().split(/\n\s*\n/).map((block,i)=>{
      const lines=block.split('\n');const line=lines.findIndex(x=>x.includes('-->'));
      if(line<0)throw new Error(`SRT cue ${i+1} has no timestamp range.`);
      const times=lines[line].split('-->');if(times.length!==2)throw new Error(`SRT cue ${i+1} has an invalid timestamp range.`);
      const [start,end]=times.map(parseSrtTimestamp);
      const caption=lines.slice(line+1).join(' ').trim();
      if(!caption||!Number.isFinite(start)||!Number.isFinite(end)||end<=start)throw new Error(`SRT cue ${i+1} has invalid text or timing.`);
      return {text:caption,start,end};
    });
  }
  function importCaptionCues(cues,mode,segments,duration) {
    if(mode==='source') {
      if(segments.length!==1||!segments[0].asset_id)throw new Error('Original-source SRT timing requires one selected video clip. For a multi-clip edit, import Short output timings instead.');
      const {source_in:start,source_out:end}=segments[0];
      if(!Number.isFinite(start)||!Number.isFinite(end)||start<0||end-start!==duration*1000)throw new Error('Set a valid clip source range matching the target duration before rebasing SRT captions.');
      cues=cues.filter(c=>c.end>start&&c.start<end).map(c=>({text:c.text,start:Math.max(c.start,start)-start,end:Math.min(c.end,end)-start}));
      if(!cues.length)throw new Error('No SRT captions fall inside this selected source range.');
    }
    try{return validateCaptionCues(cues.map(c=>({text:c.text,start:c.start/1000,end:c.end/1000})),duration);}
    catch(error){throw new Error(mode==='output'?`${error.message} If this SRT uses the original long video clock, choose Original source time.`:error.message);}
  }
  async function importSrt(event) {
    const file=event.target.files?.[0];if(!file)return;
    const id=$('#editor-project').value,revision=state.editorRevision,mode=$('#srt-timing-mode').value;
    try {
      if(!state.editorReady)throw new Error('Load an editing project before importing captions.');
      const imported=parseSrt(await file.text());
      if(id!==$('#editor-project').value||revision!==state.editorRevision||mode!==$('#srt-timing-mode').value||!state.editorReady)throw new Error('The edit changed while reading SRT. Import again when the clip is ready.');
      const rows=importCaptionCues(imported,mode,readSegments(),Number($('#duration-select').value));
      if($('.caption-row')&&!window.confirm(`Replace all existing captions with ${rows.length} SRT cues?`))return;
      renderCaptions(rows);markEditorDirty();
      toast(`Imported ${rows.length} caption cues from ${file.name}${mode==='source'?', trimmed and shifted to the Short’s clock':''}.`);
    }catch(error){toast(error.message,'error');}
    finally{event.target.value='';}
  }
  async function prepareReview(){
    const pId=$('#review-project').value, p=state.projects.find(x=>x.id===pId);
    const reviewable=Boolean(p?.render_path && p.status!=='rendering');
    $('#approve-export').disabled=!reviewable;
    $('#reject-export').disabled=!reviewable;
    if(!p){
      $('#review-player').innerHTML='<div class="review-empty"><div class="review-play-icon">▷</div><h3>Your next preview will appear here.</h3><p>Render a project from the builder, then return here to review it.</p><button class="text-button" data-view="editor">Open short builder ↗</button></div>';
      $('#review-meta').textContent='Your export details and rights status will appear here.';
    }else if(p.render_path){
      $('#review-player').innerHTML=`<video class="review-video" controls playsinline preload="metadata" src="/api/projects/${encodeURIComponent(p.id)}/preview"></video>`;
      $('#review-meta').innerHTML=`<strong>${esc(p.title)}</strong><br>${p.target_duration}s · ${p.channel_profile==='documentary'?'1920 × 1080':'1080 × 1920'} · H.264 / AAC<br>Status: ${esc(p.approval_status||'awaiting human review')}<br>Export: workspace/renders/<br><span>Watch the entire video and check captions, sound, safe zones and rights notes before deciding.</span>`;
    }else{
      $('#review-player').innerHTML='<div class="review-empty"><h3>This project has no completed render yet.</h3><p>Save an editing plan and start the render from the builder.</p></div>';
      $('#review-meta').textContent='A completed render is required before approval.';
    }
    await preparePublishing(p);
  }
  function localDateTimeValue(date) {
    const pad = n => String(n).padStart(2,'0');
    return `${date.getFullYear()}-${pad(date.getMonth()+1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
  }
  async function preparePublishing(project) {
    const approved=Boolean(project?.render_path&&project.approval_status==='approved'&&project.status!=='rendering');
    const form=$('#publish-form'), projectId=project?.id||'';
    form.hidden=!approved;
    $('#refresh-publishing').disabled=!projectId;
    $('#publish-context').textContent=approved
      ? 'Your current render is approved. Plan a release for this output; rights will be checked again before download and when recording publication.'
      : project ? 'Render and approve the current version first to add a new release. Earlier records remain visible below.' : 'Choose a project to plan a release.';
    $('#publish-zone').textContent=`Uses your browser’s local time zone (${Intl.DateTimeFormat().resolvedOptions().timeZone||'local time'}). The planned time is saved in UTC. Auto delivery requires the authorized local worker.`;
    if(state.publishingProject!==projectId) {
      state.publishingProject=projectId;
      form.reset();
      $('#publish-title').value=project?.title?.slice(0,100)||'';
      $('#publish-time').value=localDateTimeValue(new Date(Date.now()+60*60*1000));
      applyPublishPlatformLimits();
    }
    $('#publish-time').min=localDateTimeValue(new Date(Date.now()+60*1000));
    await loadPublishing(projectId);
  }
  function applyPublishPlatformLimits() {
    const instagram=$('#publish-platform').value==='instagram';
    $('#publish-description').maxLength=instagram?2200:5000;
    $('#youtube-auto-options').hidden=instagram;
    if(instagram)$('#publish-auto-youtube').checked=false;
    const auto=!instagram&&$('#publish-auto-youtube').checked;
    $('#youtube-audience-options').hidden=!auto;
    $('#publish-made-for-kids').required=auto;
    $('#publish-synthetic').required=auto;
  }
  function renderPublishing(entries) {
    const box=$('#publishing-queue');
    if(!entries.length){box.innerHTML='<div class="timeline-empty">No planned releases for this project yet.</div>';return;}
    box.innerHTML=entries.map(entry=>{
      const status=String(entry.status||'scheduled');
      const active=status==='scheduled', blocked=status==='blocked', published=status==='published';
      const platform=entry.platform==='instagram'?'Instagram':'YouTube';
      const stamp=new Date(entry.scheduled_at*1000);
      const date=Number.isFinite(stamp.getTime())?stamp.toLocaleString(undefined,{dateStyle:'medium',timeStyle:'short'}):'Unknown date';
      const path=`/api/publishing/${encodeURIComponent(entry.id)}`;
      return `<article class="publishing-item" data-publishing-id="${esc(entry.id)}">
        <div class="publishing-item-head"><div><strong>${esc(entry.title)}</strong><p>${platform} · ${esc(date)}</p></div><span class="publish-state ${active?'scheduled':blocked?'blocked':published?'published':'canceled'}">${esc(status)}</span></div>
        ${entry.auto_youtube?`<p class="field-hint">Automatic YouTube · ${esc((entry.youtube_delivery||'waiting for worker').replaceAll('_',' '))}</p>`:''}
        <p class="publishing-description">${esc(entry.description||'No description or caption.')}</p>
        ${entry.error?`<p class="publish-error">${esc(entry.error)}</p>`:''}
        ${published&&entry.published_url?`<p class="published-link">Recorded link: <span>${esc(entry.published_url)}</span></p>`:''}
        ${active?`<div class="publishing-actions"><a class="secondary-button small" href="${esc(path)}/download" download>Download approved MP4</a><button type="button" class="secondary-button small" data-publish-cancel="${esc(entry.id)}">Cancel plan</button></div>
        ${!entry.auto_youtube?`<form class="published-url-form" data-published-entry="${esc(entry.id)}"><label>Record your published URL<input type="url" name="url" maxlength="1024" placeholder="${entry.platform==='instagram'?'https://www.instagram.com/reel/…':'https://www.youtube.com/shorts/…'}" required></label><button type="submit" class="secondary-button small">Record published</button></form>`:''}`:blocked?`<button type="button" class="secondary-button small" data-publish-cancel="${esc(entry.id)}">Cancel blocked plan</button>`:''}
      </article>`;
    }).join('');
  }
  async function loadPublishing(projectId) {
    const box=$('#publishing-queue');
    if(!projectId){box.innerHTML='<div class="timeline-empty">Choose a project to view its planned releases.</div>';return;}
    box.textContent='Loading planned releases…';
    try {
      const entries=await api(`/api/projects/${encodeURIComponent(projectId)}/publishing`);
      if($('#review-project').value===projectId)renderPublishing(entries);
    } catch(error) {
      if($('#review-project').value===projectId)box.textContent=error.message;
    }
  }
  async function schedulePublication(event) {
    event.preventDefault();
    const id=$('#review-project').value;
    if(!id)return;
    const planned=new Date($('#publish-time').value);
    const seconds=Math.floor(planned.getTime()/1000);
    if(!Number.isFinite(seconds)||seconds<=Math.floor(Date.now()/1000)) {
      toast('Choose a planned release time in the future.','error');return;
    }
    const button=$('#plan-publish');
    const platform=$('#publish-platform').value;
    const description=$('#publish-description').value.trim();
    const auto_youtube=platform==='youtube'&&$('#publish-auto-youtube').checked;
    const made=$('#publish-made-for-kids').value, synthetic=$('#publish-synthetic').value;
    if(auto_youtube&&(!made||!synthetic||seconds<Math.floor(Date.now()/1000)+600)){toast('Choose audience/disclosure and a release at least ten minutes from now.','error');return;}
    if(description.length>(platform==='instagram'?2200:5000)){toast('Shorten the description for this platform.','error');return;}
    button.disabled=true;
    try {
      await api(`/api/projects/${encodeURIComponent(id)}/publishing`,{method:'POST',body:JSON.stringify({platform,title:$('#publish-title').value.trim(),description,scheduled_at:seconds,auto_youtube,youtube_made_for_kids:auto_youtube?made==='true':null,youtube_synthetic:auto_youtube?synthetic==='true':null})});
      if($('#review-project').value===id)await loadPublishing(id);
      toast(auto_youtube?'Automatic delivery queued. The authorized worker must upload and confirm the YouTube schedule.':'Manual release plan saved.');
    } catch(error){toast(error.message,'error');}
    finally{button.disabled=false;}
  }
  async function cancelPublication(button) {
    if(!window.confirm('Cancel this planned release? For an automatic delivery, keep the worker running and verify cancellation in YouTube Studio.'))return;
    const projectId=$('#review-project').value;
    button.disabled=true;
    try {
      await api(`/api/publishing/${encodeURIComponent(button.dataset.publishCancel)}/cancel`,{method:'POST',body:'{}'});
      if($('#review-project').value===projectId)await loadPublishing(projectId);
      toast('Release plan canceled.');
    } catch(error) { toast(error.message,'error'); }
    finally{button.disabled=false;}
  }
  async function recordPublication(event) {
    const form=event.target.closest('[data-published-entry]');
    if(!form)return;
    event.preventDefault();
    if(!window.confirm('Confirm you manually uploaded the planned video and this URL is the published post?'))return;
    const projectId=$('#review-project').value, button=form.querySelector('button[type="submit"]');
    button.disabled=true;
    try {
      const url=new FormData(form).get('url').trim();
      await api(`/api/publishing/${encodeURIComponent(form.dataset.publishedEntry)}/published`,{method:'POST',body:JSON.stringify({url})});
      if($('#review-project').value===projectId)await loadPublishing(projectId);
      toast('Published URL recorded locally. The platform post was not independently checked.');
    } catch(error) { toast(error.message,'error'); }
    finally{button.disabled=false;}
  }
  async function startRender(id){
    if(!id){toast('Choose a project first.','error');return;}
    try{const queued=await api(`/api/projects/${id}/render`,{method:'POST',body:'{}'});toast('Rendering your video locally…');let job=queued;const deadline=Date.now()+180000;while(['queued','validating','rendering'].includes(job.status)&&Date.now()<deadline){await new Promise(resolve=>setTimeout(resolve,650));job=await api(`/api/jobs/${queued.id}`);}if(job.status==='failed'){toast(job.error||'Render failed.','error');return;}if(job.status!=='completed'){toast('Render continues in the background. Check Review & export for its status.');return;}await refresh();$('#review-project').value=id;setView('review');prepareReview();toast('Render complete. Watch the preview and record your decision.');}
    catch(e){toast(e.message,'error');}
  }
  async function decision(value){const id=$('#review-project').value;if(!id){toast('Choose a rendered project first.','error');return;}try{const r=await api(`/api/projects/${id}/approval`,{method:'POST',body:JSON.stringify({decision:value,note:$('#approval-note').value.trim()})});await refresh();prepareReview();toast(value==='approved'?'Export approved and saved locally.':'Export rejected. Revise the plan and render a new version.');}catch(e){toast(e.message,'error');}}


  // The local director only prepares drafts and hands them into the existing
  // rights/approval/publishing workflow. No publishing endpoint is called here.
  const director = {project:null, summary:null, briefDirty:false, planDirty:false, busy:false, timer:null, request:0, mediaKey:''};
  function directorBrief(){
    return {idea:$('#director-idea').value.trim(),direction:$('#director-direction').value.trim(),
      notes:$('#director-notes').value.trim(),target_seconds:Number($('#director-duration').value),
      beat:Number($('#director-beat').value),loop:Number($('#director-loop').value),
      fps:Number($('#director-fps').value),workers:Number($('#director-workers').value),
      voice:$('#director-voice').value,visual_mode:$('#director-visual-mode').value};
  }
  function directorCanLeave(){
    return !(director.briefDirty||director.planDirty)||window.confirm('Discard unsaved Director edits?');
  }
  function directorControls(){
    const p=director.project, running=p?.job?.status==='running', locked=director.busy||running||!!p?.project_id;
    const form=$('#director-brief');
    form.querySelectorAll('input,textarea,select,button').forEach(el=>el.disabled=locked||director.planDirty);
    $('#director-new').disabled=director.busy;
    const saved=!!p&&!director.briefDirty;
    const piperMissing=p?.brief?.voice==='piper'&&!director.summary?.piper_ready;
    $('#director-voice-status').textContent=director.summary?.piper_ready?'Piper neural voice is configured locally.':'Piper is not configured. Install Piper and set YOUCASH_PIPER_MODEL before starting Studio (see README).';
    $('#director-copy').disabled=director.busy||running;
    $('#director-query').disabled=locked;
    $('#director-research').disabled=locked||!saved||!director.summary?.agent_reach||director.planDirty;
    $('#director-generate').disabled=locked||!saved||!director.summary?.local_model||director.planDirty;
    $('#director-plan').disabled=locked||!saved;
    $('#director-import').disabled=locked||!saved;
    $('#director-save-plan').disabled=locked||!saved;
    $('#director-approve').disabled=locked||!saved||director.planDirty||!p?.plan||p?.plan_approved;
    $('#director-preview').disabled=locked||!saved||piperMissing||director.planDirty||!p?.plan||p?.render_ready;
    $('#director-render').disabled=locked||!saved||piperMissing||director.planDirty||!p?.plan_approved;
    $('#director-register').disabled=locked||!saved||director.planDirty||!p?.render_ready;
    $('#director-open-studio').hidden=!p?.project_id;
    const thumbLocked=director.busy||running||!saved||director.planDirty||!p?.plan;
    for(const sel of ['#director-thumb-art','#director-thumb-render','#director-thumb-text-1','#director-thumb-text-2','#director-thumb-text-3'])$(sel).disabled=thumbLocked;
    $('#director-thumb-clear').disabled=thumbLocked||!p?.thumbnail_artwork;
    $$('#director-thumb-grid button').forEach(b=>b.disabled=thumbLocked);

    $('#director-plan-summary').textContent=p?.plan? (director.planDirty ? 'Unsaved edits — save before rendering.' :
      `${p.plan.scenes.length} scenes · ${p.plan.target_seconds}s · ${p.plan_approved?'Plan approved':'Awaiting plan approval'}`) : 'No saved episode plan.';
  }
  function directorShow(p,replaceFields=true){
    director.project=p;
    if(replaceFields){
      const b=p?.brief||{idea:'',direction:'',notes:'',target_seconds:600,beat:3,loop:20,fps:24,workers:1};
      for(const [id,k] of Object.entries({idea:'idea',direction:'direction',notes:'notes',duration:'target_seconds',beat:'beat',loop:'loop',fps:'fps',workers:'workers'}))
        $('#director-'+id).value=b[k];
      $('#director-voice').value=b.voice||(p?'flite':director.summary?.piper_ready?'piper':'flite');
      $('#director-visual-mode').value=b.visual_mode||(p?'rhythm':'motion');
      $('#director-plan').value=p?.plan?JSON.stringify(p.plan,null,2):'';
      director.briefDirty=false;director.planDirty=false;
    }
    const set=p?.thumbnail_set;
    if(replaceFields){
      for(let i=1;i<=3;i++)$('#director-thumb-text-'+i).value=p?.thumbnail_text?.[i-1]||set?.items?.[i-1]?.text||'';
    }
    $('#director-thumb-art-status').textContent=p?.thumbnail_artwork?'Local artwork imported':'Graphic layout (no imported image)';
    $('#director-thumb-grid').innerHTML=(set?.items||[]).map(item=>{
      const selected=set.selected===item.slot;
      const url=`/api/director/${encodeURIComponent(p.id)}/thumb/${encodeURIComponent(set.version)}/${item.slot}`;
      return `<article class="director-thumb-card ${selected?'chosen':''}"><img src="${url}" alt="${esc(item.text)}" loading="lazy"><strong>${esc(item.label)}</strong><button class="secondary-button" data-thumbnail-slot="${item.slot}">${selected?'Selected ✓':'Select thumbnail'}</button></article>`;
    }).join('');
    $('#director-thumb-status').textContent=p?.thumbnail_error|| (set?.selected?`Selected local JPEG: ${p.selected_thumbnail_path}. Upload this with the approved video in YouTube Studio.`:set?'Review all three and select one.':'Three thumbnails will be rendered automatically after the full documentary, or generate them now.');
    const sources=p?.research||[];
    $('#director-results').innerHTML=sources.map(row=>`<article><a href="${esc(/^https?:\/\//i.test(row.url)?row.url:'#')}" target="_blank" rel="noopener noreferrer">${esc(row.title)}</a><p class="muted">${esc(row.status)} · ${esc(row.notes)}</p></article>`).join('');
    const j=p?.job||{};
    $('#director-status').textContent=p?.project_id?'Registered — open the existing Studio to review asset rights and finish publication.':
      j.status?`${j.action}: ${j.status}${j.error?' — '+j.error:''}`:'Save an episode plan to start your production.';
    $('#director-log').hidden=!p?.log;
    $('#director-log').textContent=p?.log||'';
    const kind=p?.render_ready?'master':p?.preview_ready?'preview':'';
    const mediaKey=kind?`${p.id}/${kind}/${p.updated}`:'';
    if(mediaKey!==director.mediaKey){
      director.mediaKey=mediaKey;
      $('#director-watch').replaceChildren();
      if(kind){
        const heading=document.createElement('p');heading.textContent=kind==='master'?'Full documentary master — '+formatBytes(p.master_bytes):'First-scene review preview (1 FPS)';
        const video=document.createElement('video');video.controls=true;video.playsInline=true;video.preload='metadata';
        video.src=`/api/director/${encodeURIComponent(p.id)}/media/${kind}?v=${p.updated}`;
        $('#director-watch').append(heading,video);
      }
    }
    directorControls();
    $$('#director-list button').forEach(b=>b.setAttribute('aria-current',String(b.dataset.directorId===p?.id)));
    clearTimeout(director.timer);
    if(p?.job?.status==='running'&&state.activeView==='director'){
      const id=p.id;
      director.timer=setTimeout(async()=>{
        try{
          const next=await api(`/api/director/${encodeURIComponent(id)}`);
          if(director.project?.id!==id||state.activeView!=='director')return;
          directorShow(next,next.job?.status!=='running');
          if(next.job?.status!=='running')loadDirectorList(false);
        }catch(error){toast(error.message,'error');}
      },2000);
    }
  }
  async function loadDirectorList(reopen=true){
    try{
      const summary=await api('/api/director');
      director.summary=summary;
      $('#director-storage').textContent=`${formatBytes(summary.free_bytes)} free · ${summary.storage}`;
      $('#director-providers').textContent=`Agent Reach: ${summary.agent_reach?'available (optional)':'not installed — source notes work without it'}. Local model: ${summary.local_model||'not configured — paste a plan instead'}.`;
      $('#director-list').innerHTML=summary.projects.map(p=>`<button type="button" data-director-id="${esc(p.id)}" aria-current="${p.id===director.project?.id}">${esc(p.brief.idea.slice(0,85))}<small>${p.brief.target_seconds}s · ${p.project_id?'Studio draft':p.render_ready?'Master ready':p.job?.status==='running'?'Producing':'Draft'}${p.master_bytes?' · '+formatBytes(p.master_bytes):''}</small></button>`).join('');
      directorControls();
      if(reopen&&director.project&&!director.briefDirty&&!director.planDirty&&!director.busy)await openDirector(director.project.id,false);
      else if(reopen&&!director.project&&!director.briefDirty&&summary.projects.length)await openDirector(summary.projects[0].id,false);
    }catch(error){$('#director-storage').textContent=error.message;toast(error.message,'error');}
  }
  async function openDirector(id,confirmLeave=true){
    if(director.busy||(confirmLeave&&!directorCanLeave()))return;
    const req=++director.request;
    try{const p=await api(`/api/director/${encodeURIComponent(id)}`);
      if(req===director.request)directorShow(p);
    }catch(error){toast(error.message,'error');}
  }
  async function directorAction(action,body={}){
    const id=director.project?.id;
    if(!id||director.busy)return;
    director.busy=true;directorControls();
    try{
      const p=await api(`/api/director/${encodeURIComponent(id)}/${action}`,{method:'POST',body:JSON.stringify(body)});
      directorShow(p);loadDirectorList(false);
      return p;
    }catch(error){toast(error.message,'error');}
    finally{director.busy=false;directorControls();}
  }
  $('#director-thumb-render').addEventListener('click',()=>{
    if(director.project?.thumbnail_set?.selected&&!confirm('Generate a new set? This clears the previous thumbnail selection when successful.'))return;
    directorAction('thumbnails',{texts:[1,2,3].map(i=>$('#director-thumb-text-'+i).value.trim())});
  });
  $('#director-thumb-grid').addEventListener('click',e=>{
    const b=e.target.closest('[data-thumbnail-slot]');if(!b)return;
    directorAction('select_thumbnail',{slot:Number(b.dataset.thumbnailSlot),version:director.project.thumbnail_set.version});
  });
  $('#director-thumb-clear').addEventListener('click',()=>{
    if(confirm('Remove imported artwork and invalidate the current thumbnail set?'))directorAction('clear_thumbnail_art');
  });
  $('#director-thumb-art').addEventListener('change',async e=>{
    const f=e.target.files?.[0],target=director.project?.id;e.target.value='';if(!f)return;
    if(!confirm('Confirm that you own or have permission to use this artwork commercially. This replaces the current thumbnail set.'))return;
    try{
      const bitmap=await createImageBitmap(f);
      const canvas=document.createElement('canvas'),scale=Math.min(1,1920/Math.max(bitmap.width,bitmap.height));
      canvas.width=Math.max(1,Math.round(bitmap.width*scale));canvas.height=Math.max(1,Math.round(bitmap.height*scale));
      const ctx=canvas.getContext('2d');ctx.fillStyle='#101010';ctx.fillRect(0,0,canvas.width,canvas.height);ctx.drawImage(bitmap,0,0,canvas.width,canvas.height);bitmap.close();
      let jpeg='';
      for(const quality of [.85,.72,.55,.4,.25]){
        jpeg=canvas.toDataURL('image/jpeg',quality).split(',')[1];
        if(jpeg.length<950000)break;
      }
      if(jpeg.length>=950000)throw new Error('Artwork is too detailed. Choose a smaller source image.');
      if(director.project?.id!==target)throw new Error('Project changed while importing artwork. Select it again.');
      await directorAction('import_thumbnail_art',{authorized:true,jpeg});
    }catch(error){toast(error.message,'error');}
  });
  $('#director-new').addEventListener('click',()=>{
    if(!directorCanLeave())return;
    ++director.request;directorShow(null);$('#director-idea').focus();
  });
  $('#director-list').addEventListener('click',e=>{
    const button=e.target.closest('[data-director-id]');if(button)openDirector(button.dataset.directorId);
  });
  $('#director-brief').addEventListener('input',()=>{director.briefDirty=true;directorControls();});
  $('#director-brief').addEventListener('submit',async e=>{
    e.preventDefault();
    if(director.planDirty){toast('Save or discard the unsaved episode plan first.','error');return;}
    if(director.project){await directorAction('save',directorBrief());return;}
    director.busy=true;directorControls();
    try{const p=await api('/api/director',{method:'POST',body:JSON.stringify(directorBrief())});directorShow(p);await loadDirectorList(false);}
    catch(error){toast(error.message,'error');}
    finally{director.busy=false;directorControls();}
  });
  $('#director-copy').addEventListener('click',async()=>{
    const b=directorBrief();
    if(!b.idea){toast('Enter an idea first.','error');return;}
    const prompt=`You are the editorial research assistant for Real Questions. Research this brief with reliable books, studies and primary sources. Distinguish fictional illustrations from facts; don't invent citations. Write unique, useful narration at a natural pace, approximately 160 words/minute, without padding. Produce a JSON object compatible with YouCash with title (120 bytes max), hook (100 chars max), target_seconds equal to ${b.target_seconds}, scenes (1–120 objects with chapter 60 chars max, heading 78 chars, takeaway 145 chars, narration 15+ words and max 6000 chars), sources (objects title,url,notes). The actual research must support the claims. Include source links and original wording. For stick visual mode, every scene must have a storyboard array containing 1–40 objects with setting (home, street, cafe, park, bedroom) and action (alone, phone, talk, confront, leave, cry, walk, meet, hug, hold_hands, wait, sit, pack, draw). Optional companion (partner/friend/support), mood (auto/warm/cold/overcast/night/rain/golden), camera (auto/wide/medium/close/two_shot/detail/pan), emotion (auto/calm/happy/sad/shocked/angry/worried/relieved), and cue (one-based spoken chunk index; start at 1, strictly increasing, all shots or none). Use original fictional stories, label fiction, and do not invent sources. Brief: ${JSON.stringify(b)}. Optional unverified candidate links (inspect them before citing): ${JSON.stringify((director.project?.research||[]).map(x=>({title:x.title,url:x.url})))}`;
    try{await navigator.clipboard.writeText(prompt);toast('Assistant brief copied. Paste the completed JSON plan back here.');}
    catch(e){toast('Clipboard unavailable; copy your idea and notes manually.','error');}
  });
  $('#director-research').addEventListener('click',()=>{
    const query=$('#director-query').value.trim();if(query)directorAction('research',{query});else toast('Enter a focused research question.','error');
  });
  $('#director-generate').addEventListener('click',()=>{
    if(director.project?.plan&&!confirm('Replace the saved plan with a new local-model draft?'))return;
    directorAction('generate');
  });
  $('#director-plan').addEventListener('input',()=>{director.planDirty=true;directorControls();});
  $('#director-import').addEventListener('change',async e=>{
    const f=e.target.files?.[0];if(!f)return;
    if(f.size>1000000){toast('Plan JSON must be under 1 MB.','error');return;}
    try{$('#director-plan').value=JSON.stringify(JSON.parse(await f.text()),null,2);director.planDirty=true;directorControls();}
    catch(error){toast('Invalid JSON plan.','error');}finally{e.target.value='';}
  });
  $('#director-save-plan').addEventListener('click',()=>{
    try{directorAction('save_plan',{plan:JSON.parse($('#director-plan').value)});}
    catch(error){toast('Episode plan must be valid JSON.','error');}
  });
  $('#director-approve').addEventListener('click',()=>{
    if(confirm('Confirm you reviewed the script, evidence and original storytelling?'))directorAction('approve_plan',{approved:true});
  });
  $('#director-preview').addEventListener('click',()=>directorAction('preview'));
  $('#director-render').addEventListener('click',()=>directorAction('render'));
  $('#director-register').addEventListener('click',()=>{
    if(confirm('Have you watched the complete master and checked accuracy, pacing and originality? This creates an unapproved Studio draft, not a YouTube upload.'))directorAction('register',{reviewed:true});
  });
  $('#director-open-studio').addEventListener('click',async()=>{
    const id=director.project?.project_id;if(!id)return;
    try{await refresh();state.activeProject=id;$('#asset-project').value=id;setView('assets');toast('Review rights, then open the builder and render the approved export.');}
    catch(error){toast(error.message,'error');}
  });
  directorShow(null);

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
  $('#editor-project').addEventListener('change',e=>{if(!canSwitchEditor(e.target.value)){e.target.value=state.editorProject;return;}state.activeProject=e.target.value;prepareEditor();});
  $('#review-project').addEventListener('change',prepareReview);
  $('#publish-form').addEventListener('submit',schedulePublication);
  $('#publish-platform').addEventListener('change',applyPublishPlatformLimits);$('#publish-auto-youtube').addEventListener('change',applyPublishPlatformLimits);
  $('#refresh-publishing').addEventListener('click',()=>loadPublishing($('#review-project').value));
  $('#publishing-queue').addEventListener('click',event=>{const button=event.target.closest('[data-publish-cancel]');if(button)cancelPublication(button);});
  $('#publishing-queue').addEventListener('submit',recordPublication);
  $('#srt-file').addEventListener('change',importSrt);$('#add-segment').addEventListener('click',addSegment);$('#add-caption').addEventListener('click',addCaption);$('#clear-captions').addEventListener('click',clearCaptions);
  const editFields='#hook-text,.segment-asset,.segment-in,.segment-out,.caption-text,.caption-start,.caption-end,#caption-color,#caption-position,#caption-size,#music-asset';
  $('#view-editor').addEventListener('input',e=>{if(e.target.matches(editFields))markEditorDirty();});
  $('#view-editor').addEventListener('change',e=>{if(e.target.matches(editFields))markEditorDirty();});
  $('#save-timeline').addEventListener('click',saveTimeline);$('#render-short').addEventListener('click',async()=>{const id=await saveTimeline();if(id)await startRender(id);});$('#hook-text').addEventListener('input',e=>$('#hook-counter').textContent=`${e.target.value.length} / 100`);
  $('#duration-select').addEventListener('change',e=>{const id=$('#editor-project').value;const p=state.projects.find(x=>x.id===id);if(p&&Number(e.target.value)!==p.target_duration)toast('Target duration comes from project settings. Create a new project to change it.','error');e.target.value=String(p?.target_duration||30);});
  $('#reject-export').addEventListener('click',()=>decision('rejected'));$('#approve-export').addEventListener('click',()=>decision('approved'));
  $('#help-button').addEventListener('click',()=>toast('Put authorised local footage in workspace/inbox. Create a project, scan, record rights, build a timeline, render and review.'));
  $('#phone-tilt').addEventListener('pointermove',e=>{const r=e.currentTarget.getBoundingClientRect();const x=(e.clientX-r.left)/r.width-.5,y=(e.clientY-r.top)/r.height-.5;e.currentTarget.style.transform=`rotateY(${-13+x*16}deg) rotateX(${3-y*10}deg) rotateZ(${-3+x*2}deg)`;});$('#phone-tilt').addEventListener('pointerleave',e=>e.currentTarget.style.transform='rotateY(-13deg) rotateX(3deg) rotateZ(-3deg)');
  $$('.thumb').forEach(t=>t.addEventListener('click',()=>{$$('.thumb').forEach(b=>b.classList.toggle('active',b===t));const scene=t.dataset.scene;const screen=$('#phone-screen');screen.classList.remove('flip-transition');void screen.offsetWidth;screen.classList.add('flip-transition');screen.style.background=scene==='dusk'?'radial-gradient(ellipse at 51% 34%,#edc89188,transparent 34%),radial-gradient(ellipse at 60% 85%,#b9566477,transparent 38%),linear-gradient(160deg,#31354b,#8e5963 52%,#211b2d)':scene==='ember'?'radial-gradient(ellipse at 51% 34%,#ffd57a99,transparent 34%),radial-gradient(ellipse at 60% 85%,#bd423d88,transparent 38%),linear-gradient(160deg,#442a3b,#9a493e 52%,#201621)':'';$('#scene-caption').innerHTML=scene==='dusk'?'POV: the sun<br>sets on the old way.':scene==='ember'?'POV: you chose<br>to start again.':'POV: you chose<br>the harder path.';}));
  const glow=document.createElement('div');glow.className='cursor-glow';document.body.append(glow);window.addEventListener('pointermove',e=>{glow.style.left=`${e.clientX}px`;glow.style.top=`${e.clientY}px`;const card=e.target.closest('.reveal,.project-card,.preview-panel,.workflow-panel');if(card){const r=card.getBoundingClientRect();card.style.setProperty('--mx',`${e.clientX-r.left}px`);card.style.setProperty('--my',`${e.clientY-r.top}px`);}});
  setEditorReady(false);
  if(location.hash.slice(1)&&views.includes(location.hash.slice(1)))setView(location.hash.slice(1));
  refresh().then(()=>{if(state.activeView==='review')prepareReview();else if(state.activeView==='editor')prepareEditor();else if(state.activeView==='assets')renderAssets();}).catch(e=>toast(`Studio could not load: ${e.message}`,'error'));
})();
