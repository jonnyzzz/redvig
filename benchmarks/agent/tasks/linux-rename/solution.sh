git grep -lwz bio_iter_iovec | xargs -0 sed -i 's/\bbio_iter_iovec\b/bio_iter_bvec/g'
