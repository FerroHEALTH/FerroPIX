{{/*
SPDX-FileCopyrightText: Cadasto B.V.
SPDX-License-Identifier: BUSL-1.1
*/}}

{{/* The release's base name, at most 63 characters. */}}
{{- define "ferropix.fullname" -}}
{{- if contains .Chart.Name .Release.Name -}}
{{- .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- printf "%s-%s" .Release.Name .Chart.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}
{{- end -}}

{{/*
The in-cluster FHIR base the PIXm Manager and the PDQm Supplier answer
under: the server's Service, its port, `[server] base_path` and `/fhir`. A
parent chart that takes this chart as a dependency includes it to reach
PIXm (ITI-83) and PDQm (ITI-78).
*/}}
{{- define "ferropix.fhirBaseUrl" -}}
{{- $base := .Values.config.server.base_path | default "" | trimSuffix "/" -}}
{{- printf "http://%s.%s.svc:%v%s/fhir" (include "ferropix.fullname" .) .Release.Namespace .Values.service.port $base -}}
{{- end -}}

{{/* The console's name. */}}
{{- define "ferropix.console" -}}
{{- printf "%s-console" (include "ferropix.fullname" .) | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{/* The labels every object carries. */}}
{{- define "ferropix.labels" -}}
app.kubernetes.io/name: {{ .Chart.Name }}
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" }}
{{- end -}}

{{/* The selector of the server's pods. */}}
{{- define "ferropix.selector" -}}
app.kubernetes.io/name: {{ .Chart.Name }}
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/component: server
{{- end -}}

{{/* The selector of the console's pods. */}}
{{- define "ferropix.consoleSelector" -}}
app.kubernetes.io/name: {{ .Chart.Name }}
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/component: console
{{- end -}}

{{/* An image reference: the digest when set, else the tag, else appVersion. */}}
{{- define "ferropix.image" -}}
{{- $image := index . 0 -}}
{{- $chart := index . 1 -}}
{{- if $image.digest -}}
{{- printf "%s@%s" $image.repository $image.digest -}}
{{- else -}}
{{- printf "%s:%s" $image.repository (default $chart.AppVersion $image.tag) -}}
{{- end -}}
{{- end -}}

{{/* The service account's name. */}}
{{- define "ferropix.serviceAccount" -}}
{{- if .Values.serviceAccount.create -}}
{{- default (include "ferropix.fullname" .) .Values.serviceAccount.name -}}
{{- else -}}
{{- default "default" .Values.serviceAccount.name -}}
{{- end -}}
{{- end -}}

{{/* The Pod Security Standards "Restricted" container context, with a read-only root. */}}
{{- define "ferropix.containerSecurity" -}}
allowPrivilegeEscalation: false
readOnlyRootFilesystem: true
runAsNonRoot: true
runAsUser: 65532
runAsGroup: 65532
capabilities:
  drop: ["ALL"]
seccompProfile:
  type: RuntimeDefault
{{- end -}}

{{/*
The pod-level isolation both workloads share: no Service environment
variables, the user namespace and the supplemental groups policy of the
values. hostUsers true is the API default, so it renders only when false.
*/}}
{{- define "ferropix.podIsolation" -}}
enableServiceLinks: false
{{- if not (kindIs "bool" .Values.hostUsers) }}
{{- fail "hostUsers must be true or false" }}
{{- end }}
{{- if not .Values.hostUsers }}
hostUsers: false
{{- end }}
{{- end -}}

{{/* The pod security context both workloads share. */}}
{{- define "ferropix.podSecurity" -}}
runAsNonRoot: true
fsGroup: 65532
{{- with .Values.supplementalGroupsPolicy }}
{{- if not (has . (list "Merge" "Strict")) }}
{{- fail "supplementalGroupsPolicy must be Merge, Strict or empty" }}
{{- end }}
supplementalGroupsPolicy: {{ . }}
{{- end }}
seccompProfile:
  type: RuntimeDefault
{{- end -}}

{{/* The server's configuration: the values' map with the chart's own keys. */}}
{{- define "ferropix.config" -}}
{{- $config := deepCopy .Values.config -}}
{{- $db := default dict (get $config "db") -}}
{{- $_ := set $db "url_file" "/run/secrets/ferropix/db-url" -}}
{{- $_ := set $db "data_key_file" "/run/secrets/ferropix/data-key" -}}
{{- $_ := set $config "db" $db -}}
{{- $report := default dict (get $config "usage_report") -}}
{{- $_ := set $report "enabled" .Values.usageReport.enabled -}}
{{- $_ := set $report "deployment" "helm" -}}
{{- $_ := set $report "state_dir" "/var/lib/ferropix" -}}
{{- $_ := set $config "usage_report" $report -}}
{{- toToml $config -}}
{{- end -}}

{{/* The volume mounts of the server's containers. */}}
{{- define "ferropix.serverMounts" -}}
- name: config
  mountPath: /etc/ferropix
  readOnly: true
- name: secrets
  mountPath: /run/secrets/ferropix
  readOnly: true
- name: state
  mountPath: /var/lib/ferropix
- name: tmp
  mountPath: /tmp
{{- if .Values.database.caConfigMap }}
{{- /* The database CA, for a URL's sslrootcert=/etc/ferropix-db-ca/ca.crt
(PostgreSQL 19 documentation, section 32.19.1). */}}
- name: db-ca
  mountPath: /etc/ferropix-db-ca
  readOnly: true
{{- end }}
{{- with .Values.extraVolumeMounts }}
{{ toYaml . }}
{{- end }}
{{- end -}}
