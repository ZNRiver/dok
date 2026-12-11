# Modified for Dok from Terax by Crynta. See NOTICE.
# dok-shell-integration (zprofile)
#
# See zshenv.zsh for how ZDOTDIR is handled and the rationale on the trailing `:`.
{
  _dok_zdotdir="$ZDOTDIR"
  _dok_user_zdotdir="${DOK_USER_ZDOTDIR:-$HOME}"
  ZDOTDIR="$_dok_user_zdotdir"
  [ -f "$_dok_user_zdotdir/.zprofile" ] && source "$_dok_user_zdotdir/.zprofile"
  if [[ "${ZDOTDIR-}" != "$_dok_user_zdotdir" || -n "${DOK_USER_ZDOTDIR-}" ]]; then
    export DOK_USER_ZDOTDIR="${ZDOTDIR:-$HOME}"
  fi
  ZDOTDIR="$_dok_zdotdir"
  unset _dok_zdotdir _dok_user_zdotdir
}
:
