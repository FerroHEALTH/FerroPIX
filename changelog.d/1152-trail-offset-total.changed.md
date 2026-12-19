- `GET /operator/actions` pages by `offset` and answers `total`, the actions
  its filter matches, and an export cut at its limit names the offset of
  the rest in `x-ferropix-next`. Breaking: the `after` cursor and `next`
  are gone.
